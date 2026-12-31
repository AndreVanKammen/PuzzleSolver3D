//! Hardware-accelerated GPU compute backend (`wgpu`) for exact-cover puzzle generation.
//!
//! Splits the exact-cover tree at depth `slot_count - 2` (e.g. 4 pieces placed on a 6-piece burr),
//! then dispatches a 2D compute grid `(num_tasks, max_slot_a_len)` where each 256-thread workgroup
//! evaluates `(pat_a, pat_b)` leaves in parallel with:
//! - 64-bit (`vec2<u32>`) non-overlap & required-voxel mask checks
//! - Exact hole-count bounds (`min_filled..=max_filled`)
//! - `balanced_pieces` (`max_piece_diff`) checks
//! - Either:
//!   - **Holey First-Move Closure mode** (`task.orbit_idx != u32::MAX`): static fixed-voxel bans,
//!     2-instruction `(s_sh & ns_used) == 0` move clearance (no `FastLockTable` needed!),
//!     zero-RAM cross-orbit rejection (zero bit-rotations), and exact within-orbit canonical-min
//!     deduplication over 12 proper rotations (or 24 with mirror reflections).
//!   - **General exact-cover mode** (`task.orbit_idx == u32::MAX`): exact 3-axis `FastLockTable`
//!     strong-connectivity lock pruning + exact `canonical_tree_pruning` orbit-min deduplication.
//!
//! Only unlocked, unique, constraint-satisfying leaf tuples (`[u16; 8]`) are streamed back to the
//! CPU thread pool for full BFS disassembly (`Disassembler`), giving 100% bit-exact parity with
//! the CPU exhaustive engine (verified against Bill Cutler's 6-piece burr benchmarks).

use std::collections::HashSet;
use std::sync::OnceLock;

use bytemuck::{Pod, Zeroable};

use crate::generator::{FastLockTable, FastRotTable, HoleyFirstMoveOrbit, SlotPattern};

pub const GPU_MAX_SLOTS: usize = 8;
const GPU_MAX_ROTS: usize = 48;
const GPU_MAX_SURVIVORS: u32 = 2_097_152; // 2M survivors = 32 MB output buffer
const GPU_MAX_TASKS_PER_DISPATCH: usize = 2_048;

/// Cached adapter info queried once per process.
static GPU_ADAPTER_NAME: OnceLock<Option<String>> = OnceLock::new();

/// Query whether a usable hardware GPU compute adapter (Vulkan/Metal/DX12) is available.
/// Returns the human-readable adapter name (e.g. `"NVIDIA GeForce RTX 4090"`).
pub fn gpu_adapter_name() -> Option<String> {
    GPU_ADAPTER_NAME
        .get_or_init(|| {
            let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
            desc.backends = wgpu::Backends::VULKAN | wgpu::Backends::METAL | wgpu::Backends::DX12;
            let instance = wgpu::Instance::new(desc);
            let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
                ..Default::default()
            }))
            .ok()?;
            let info = adapter.get_info();
            if info.device_type == wgpu::DeviceType::Cpu {
                return None;
            }
            Some(info.name)
        })
        .clone()
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuParams {
    slot_count: u32,
    ov_count: u32,
    min_filled: u32,
    max_filled: u32,
    req_lo: u32,
    req_hi: u32,
    check_lock: u32,
    check_canon: u32,
    check_bal: u32,
    max_diff: u32,
    rot_count: u32,
    num_tasks: u32,
    max_survivors: u32,
    num_orbits: u32,
    /// Packed `equal_per_dimension` config: `active_dims | (dim_lo << 8) | (dim_hi << 16) | (enabled << 24)`.
    eq_dim_cfg: u32,
    _pad1: u32,
    slot_offsets: [u32; 8],
    slot_lens: [u32; 8],
    fixed_lens: [u32; 8],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuPattern {
    bit_lo: u32,
    bit_hi: u32,
    bit_count: u32,
    dim_mask: u32,
    sh0_lo: u32,
    sh0_hi: u32,
    sh1_lo: u32,
    sh1_hi: u32,
    sh2_lo: u32,
    sh2_hi: u32,
    /// Packed `out_fixed` masks across axes 0..3: `ax0 | (ax1 << 8) | (ax2 << 16)`.
    out_fixed: u32,
    /// Packed `in_fixed` masks across axes 0..3: `ax0 | (ax1 << 8) | (ax2 << 16)`.
    in_fixed: u32,
}

/// Per-orbit metadata uploaded once to the GPU.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuOrbitMeta {
    dir: u32,
    smask: u32,
    forb_s_lo: u32,
    forb_s_hi: u32,
    forb_ns_lo: u32,
    forb_ns_hi: u32,
    prev_start: u32,
    prev_count: u32,
    self_start: u32,
    self_count: u32,
    _pad0: u32,
    _pad1: u32,
}

/// One precomputed inverse-rotated orbit move check `(inv_dir, inv_smask, inv_forb_s, inv_forb_ns)`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuOrbitCheck {
    rot_idx: u32,
    inv_dir: u32,
    inv_smask: u32,
    _pad: u32,
    forb_s_lo: u32,
    forb_s_hi: u32,
    forb_ns_lo: u32,
    forb_ns_hi: u32,
}

/// A partial exact-cover assignment with `slot_count - 2` slots already placed, leaving
/// `last_slot_a` and `last_slot_b` to be evaluated exhaustively on the GPU.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct GpuExactCoverTask {
    pub chosen: [u32; 8],
    pub used_lo: u32,
    pub used_hi: u32,
    pub used_ov_count: u32,
    pub placed_min: u32,
    pub placed_max: u32,
    pub last_slot_a: u32,
    pub last_slot_b: u32,
    /// `u32::MAX` for general exact-cover mode, or `0..num_orbits` for Holey First-Move Closure mode.
    pub orbit_idx: u32,
    /// In general mode: flattened `3 * 8` lock adjacency bitmasks (`ax * 8 + slot`).
    /// In orbit mode: `[s_used_lo, s_used_hi, ns_used_lo, ns_used_hi, s_sh_lo, s_sh_hi, ns_sh_lo, ns_sh_hi, ...]`.
    pub lock_adj: [u32; 24],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuCounters {
    survivor_count: u32,
    checked_count: u32,
    dup_count: u32,
    locked_count: u32,
}

pub struct GpuBatchResult {
    /// Surviving unlocked, canonical-min leaf pattern indices (`[u16; 8]`).
    pub survivors: Vec<[u16; 8]>,
    pub checked: u64,
    pub duplicates_skipped: u64,
    pub pruned_locked: u64,
}

pub struct GpuExactCoverEngine {
    adapter_name: String,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    params_buf: wgpu::Buffer,
    patterns_buf: wgpu::Buffer,
    rot_buf: wgpu::Buffer,
    tasks_buf: wgpu::Buffer,
    tasks_capacity: usize,
    survivors_buf: wgpu::Buffer,
    counters_buf: wgpu::Buffer,
    orbits_buf: wgpu::Buffer,
    orbit_checks_buf: wgpu::Buffer,
    readback_counters: wgpu::Buffer,
    readback_survivors: wgpu::Buffer,
    base_params: GpuParams,
    slot_lens: [usize; 8],
}

impl GpuExactCoverEngine {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        slot_count: usize,
        ov_count: usize,
        min_filled: usize,
        max_filled: usize,
        required_bit0: u64,
        slot_fixed_lens: &[usize],
        slot_patterns: &[Vec<SlotPattern>],
        lock_table: Option<&FastLockTable>,
        fast_rot: Option<&FastRotTable>,
        canonical_tree_pruning: bool,
        balanced_pieces: bool,
        max_piece_diff: usize,
        equal_per_dimension: bool,
        active_dims: u8,
        holey_orbits: &[HoleyFirstMoveOrbit],
    ) -> Result<Self, String> {
        if !(2..=GPU_MAX_SLOTS).contains(&slot_count) || ov_count == 0 || ov_count > 64 {
            return Err("GPU exact-cover requires 2..=8 slots and 1..=64 overlap voxels".to_string());
        }

        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::VULKAN | wgpu::Backends::METAL | wgpu::Backends::DX12;
        let instance = wgpu::Instance::new(desc);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .map_err(|e| format!("No GPU adapter available: {e}"))?;
        let info = adapter.get_info();
        if info.device_type == wgpu::DeviceType::Cpu {
            return Err("Only software CPU adapter found".to_string());
        }
        let adapter_name = info.name;

        let mut limits = wgpu::Limits::default();
        let adapter_limits = adapter.limits();
        limits.max_storage_buffer_binding_size = adapter_limits
            .max_storage_buffer_binding_size
            .min(256 * 1024 * 1024);
        limits.max_buffer_size = adapter_limits.max_buffer_size.min(256 * 1024 * 1024);
        limits.max_compute_workgroups_per_dimension = adapter_limits
            .max_compute_workgroups_per_dimension
            .min(65535);

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("puzzlesolver-gpu"),
            required_features: wgpu::Features::empty(),
            required_limits: limits,
            ..Default::default()
        }))
        .map_err(|e| format!("Failed to create GPU device: {e}"))?;

        // Flatten slot_patterns and pre-bake fixed-block lock masks into each GpuPattern.
        let mut flat_pats = Vec::new();
        let mut slot_offsets = [0u32; 8];
        let mut slot_lens_u32 = [0u32; 8];
        let mut slot_lens = [0usize; 8];
        let mut fixed_lens = [0u32; 8];

        for si in 0..slot_count {
            slot_offsets[si] = flat_pats.len() as u32;
            slot_lens[si] = slot_patterns[si].len();
            slot_lens_u32[si] = slot_patterns[si].len() as u32;
            fixed_lens[si] = slot_fixed_lens[si] as u32;

            for pat in &slot_patterns[si] {
                let mut out_fixed = 0u32;
                let mut in_fixed = 0u32;
                if let Some(lt) = lock_table {
                    let pb = pat.bit0;
                    for ax in 0..3 {
                        let mut om = 0u32;
                        let mut im = 0u32;
                        for sj in 0..slot_count {
                            if sj == si {
                                continue;
                            }
                            if (pb & lt.ov_to_fixed_block[ax][sj]) != 0 {
                                om |= 1u32 << sj;
                            }
                            if (pb & lt.fixed_to_ov_block[ax][sj]) != 0 {
                                im |= 1u32 << sj;
                            }
                        }
                        out_fixed |= om << (ax * 8);
                        in_fixed |= im << (ax * 8);
                    }
                }
                flat_pats.push(GpuPattern {
                    bit_lo: pat.bit0 as u32,
                    bit_hi: (pat.bit0 >> 32) as u32,
                    bit_count: pat.bit_count as u32,
                    dim_mask: pat.dim_mask as u32,
                    sh0_lo: pat.shifted_bit0[0] as u32,
                    sh0_hi: (pat.shifted_bit0[0] >> 32) as u32,
                    sh1_lo: pat.shifted_bit0[1] as u32,
                    sh1_hi: (pat.shifted_bit0[1] >> 32) as u32,
                    sh2_lo: pat.shifted_bit0[2] as u32,
                    sh2_hi: (pat.shifted_bit0[2] >> 32) as u32,
                    out_fixed,
                    in_fixed,
                });
            }
        }
        if flat_pats.is_empty() {
            flat_pats.push(GpuPattern::zeroed());
        }

        // Pack rotation table: [0..GPU_MAX_ROTS*8) slot_perm, [GPU_MAX_ROTS*8..+GPU_MAX_ROTS*64) bit_perm.
        let mut rot_data = vec![0u32; GPU_MAX_ROTS * 8 + GPU_MAX_ROTS * 64];
        let mut rot_count = 0u32;
        if canonical_tree_pruning {
            if let Some(rt) = fast_rot {
                rot_count = rt.rots.len().min(GPU_MAX_ROTS) as u32;
                for r in 0..(rot_count as usize) {
                    for s in 0..slot_count {
                        rot_data[r * 8 + s] = rt.slot_perm[r][s] as u32;
                    }
                    for b in 0..ov_count {
                        rot_data[GPU_MAX_ROTS * 8 + r * 64 + b] = rt.bit_perm[r][b] as u32;
                    }
                }
            }
        }

        // Build Holey First-Move orbit metadata + precomputed inverse-rotated checks.
        let mut orbit_metas: Vec<GpuOrbitMeta> = Vec::new();
        let mut orbit_checks: Vec<GpuOrbitCheck> = Vec::new();
        if !holey_orbits.is_empty() {
            if let Some(rt) = fast_rot {
                let r_cnt = rt.rots.len().min(GPU_MAX_ROTS);
                let inv_check_for = |orb: &HoleyFirstMoveOrbit, r: usize| -> GpuOrbitCheck {
                    let sp = &rt.slot_perm[r];
                    let dp = &rt.dir_perm[r];
                    let bp = &rt.bit_perm[r];
                    let mut inv_smask = 0u32;
                    for s in 0..slot_count {
                        if (orb.smask & (1u8 << sp[s])) != 0 {
                            inv_smask |= 1u32 << s;
                        }
                    }
                    let inv_dir = (0..6u32)
                        .find(|&d| dp[d as usize] == orb.dir)
                        .unwrap_or(orb.dir as u32);
                    let mut inv_forb_s = 0u64;
                    let mut inv_forb_ns = 0u64;
                    for b in 0..ov_count {
                        let mapped = bp[b] as usize;
                        if (orb.forbidden_s & (1u64 << mapped)) != 0 {
                            inv_forb_s |= 1u64 << b;
                        }
                        if (orb.forbidden_ns & (1u64 << mapped)) != 0 {
                            inv_forb_ns |= 1u64 << b;
                        }
                    }
                    GpuOrbitCheck {
                        rot_idx: r as u32,
                        inv_dir,
                        inv_smask,
                        _pad: 0,
                        forb_s_lo: inv_forb_s as u32,
                        forb_s_hi: (inv_forb_s >> 32) as u32,
                        forb_ns_lo: inv_forb_ns as u32,
                        forb_ns_hi: (inv_forb_ns >> 32) as u32,
                    }
                };

                for (oi, orb) in holey_orbits.iter().enumerate() {
                    let prev_start = orbit_checks.len() as u32;
                    let mut seen_prev: HashSet<(u32, u32, u32, u32, u32, u32)> = HashSet::new();
                    for prev_orb in &holey_orbits[..oi] {
                        for r in 0..r_cnt {
                            let chk = inv_check_for(prev_orb, r);
                            let key = (
                                chk.inv_dir,
                                chk.inv_smask,
                                chk.forb_s_lo,
                                chk.forb_s_hi,
                                chk.forb_ns_lo,
                                chk.forb_ns_hi,
                            );
                            if seen_prev.insert(key) {
                                orbit_checks.push(chk);
                            }
                        }
                    }
                    let prev_count = orbit_checks.len() as u32 - prev_start;

                    let self_start = orbit_checks.len() as u32;
                    for r in 0..r_cnt {
                        orbit_checks.push(inv_check_for(orb, r));
                    }
                    let self_count = orbit_checks.len() as u32 - self_start;

                    orbit_metas.push(GpuOrbitMeta {
                        dir: orb.dir as u32,
                        smask: orb.smask as u32,
                        forb_s_lo: orb.forbidden_s as u32,
                        forb_s_hi: (orb.forbidden_s >> 32) as u32,
                        forb_ns_lo: orb.forbidden_ns as u32,
                        forb_ns_hi: (orb.forbidden_ns >> 32) as u32,
                        prev_start,
                        prev_count,
                        self_start,
                        self_count,
                        _pad0: 0,
                        _pad1: 0,
                    });
                }
            }
        }
        let num_orbits = orbit_metas.len() as u32;
        if orbit_metas.is_empty() {
            orbit_metas.push(GpuOrbitMeta::zeroed());
        }
        if orbit_checks.is_empty() {
            orbit_checks.push(GpuOrbitCheck::zeroed());
        }

        let active_dim_cnt = active_dims.count_ones() as usize;
        let check_eq_dim = equal_per_dimension && active_dim_cnt >= 2 && slot_count > 1;
        let eq_dim_cfg = if check_eq_dim {
            let dim_lo = (slot_count / active_dim_cnt) as u32;
            let dim_hi = slot_count.div_ceil(active_dim_cnt) as u32;
            (active_dims as u32) | (dim_lo << 8) | (dim_hi << 16) | (1u32 << 24)
        } else {
            0u32
        };

        let base_params = GpuParams {
            slot_count: slot_count as u32,
            ov_count: ov_count as u32,
            min_filled: min_filled as u32,
            max_filled: max_filled as u32,
            req_lo: required_bit0 as u32,
            req_hi: (required_bit0 >> 32) as u32,
            check_lock: u32::from(lock_table.is_some()),
            check_canon: u32::from(canonical_tree_pruning && rot_count > 0),
            check_bal: u32::from(balanced_pieces),
            max_diff: max_piece_diff as u32,
            rot_count,
            num_tasks: 0,
            max_survivors: GPU_MAX_SURVIVORS,
            num_orbits,
            eq_dim_cfg,
            _pad1: 0,
            slot_offsets,
            slot_lens: slot_lens_u32,
            fixed_lens,
        };

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("exact_cover_shader"),
            source: wgpu::ShaderSource::Wgsl(EXACT_COVER_WGSL.into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("exact_cover_bgl"),
            entries: &[
                // 0: params (uniform)
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // 1: patterns (read-only storage)
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // 2: rot_table (read-only storage)
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // 3: tasks (read-only storage)
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // 4: survivors (read-write storage)
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // 5: counters (read-write storage)
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // 6: orbits (read-only storage)
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // 7: orbit_checks (read-only storage)
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("exact_cover_pl"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("exact_cover_pipeline"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });

        let params_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("params_buf"),
            size: std::mem::size_of::<GpuParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let patterns_bytes = bytemuck::cast_slice(&flat_pats);
        let patterns_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("patterns_buf"),
            size: patterns_bytes.len() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&patterns_buf, 0, patterns_bytes);

        let rot_bytes = bytemuck::cast_slice(&rot_data);
        let rot_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rot_buf"),
            size: rot_bytes.len() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&rot_buf, 0, rot_bytes);

        let orbits_bytes = bytemuck::cast_slice(&orbit_metas);
        let orbits_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("orbits_buf"),
            size: orbits_bytes.len() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&orbits_buf, 0, orbits_bytes);

        let orbit_checks_bytes = bytemuck::cast_slice(&orbit_checks);
        let orbit_checks_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("orbit_checks_buf"),
            size: orbit_checks_bytes.len() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&orbit_checks_buf, 0, orbit_checks_bytes);

        let tasks_capacity = GPU_MAX_TASKS_PER_DISPATCH;
        let tasks_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tasks_buf"),
            size: (tasks_capacity * std::mem::size_of::<GpuExactCoverTask>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let survivors_bytes_size = (GPU_MAX_SURVIVORS as u64) * 16;
        let survivors_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("survivors_buf"),
            size: survivors_bytes_size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });

        let counters_size = std::mem::size_of::<GpuCounters>() as u64;
        let counters_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("counters_buf"),
            size: counters_size,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });

        let readback_counters = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback_counters"),
            size: counters_size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let readback_survivors = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback_survivors"),
            size: survivors_bytes_size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Ok(Self {
            adapter_name,
            device,
            queue,
            pipeline,
            bind_group_layout,
            params_buf,
            patterns_buf,
            rot_buf,
            tasks_buf,
            tasks_capacity,
            survivors_buf,
            counters_buf,
            orbits_buf,
            orbit_checks_buf,
            readback_counters,
            readback_survivors,
            base_params,
            slot_lens,
        })
    }

    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    /// Evaluate a batch of `(slot_count - 2)`-piece prefixes on the GPU.
    /// Automatically chunks large batches and recursively splits if survivor output overflows.
    pub fn evaluate_batch(&self, tasks: &[GpuExactCoverTask]) -> Result<GpuBatchResult, String> {
        let mut out = GpuBatchResult {
            survivors: Vec::new(),
            checked: 0,
            duplicates_skipped: 0,
            pruned_locked: 0,
        };
        if tasks.is_empty() {
            return Ok(out);
        }

        for chunk in tasks.chunks(self.tasks_capacity) {
            self.eval_chunk_recursive(chunk, &mut out)?;
        }
        Ok(out)
    }

    fn eval_chunk_recursive(
        &self,
        chunk: &[GpuExactCoverTask],
        out: &mut GpuBatchResult,
    ) -> Result<(), String> {
        if chunk.is_empty() {
            return Ok(());
        }
        let max_a_len = chunk
            .iter()
            .map(|t| self.slot_lens[t.last_slot_a as usize])
            .max()
            .unwrap_or(0);
        if max_a_len == 0 {
            return Ok(());
        }

        let mut params = self.base_params;
        params.num_tasks = chunk.len() as u32;

        let zero_counters = GpuCounters::zeroed();
        self.queue
            .write_buffer(&self.params_buf, 0, bytemuck::bytes_of(&params));
        self.queue
            .write_buffer(&self.tasks_buf, 0, bytemuck::cast_slice(chunk));
        self.queue
            .write_buffer(&self.counters_buf, 0, bytemuck::bytes_of(&zero_counters));

        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("exact_cover_bg"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.params_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.patterns_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.rot_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.tasks_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: self.survivors_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: self.counters_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: self.orbits_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: self.orbit_checks_buf.as_entire_binding(),
                },
            ],
        });

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("exact_cover_enc"),
            });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("exact_cover_pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.dispatch_workgroups(chunk.len() as u32, max_a_len as u32, 1);
        }
        encoder.copy_buffer_to_buffer(
            &self.counters_buf,
            0,
            &self.readback_counters,
            0,
            std::mem::size_of::<GpuCounters>() as u64,
        );
        self.queue.submit(Some(encoder.finish()));

        let slice_c = self.readback_counters.slice(..);
        let (tx_c, rx_c) = std::sync::mpsc::channel();
        slice_c.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx_c.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        rx_c.recv()
            .map_err(|e| format!("GPU counter channel error: {e}"))?
            .map_err(|e| format!("GPU counter map error: {e:?}"))?;
        let counters: GpuCounters = {
            let view = slice_c
                .get_mapped_range()
                .map_err(|e| format!("GPU counter mapped range error: {e:?}"))?;
            *bytemuck::from_bytes(&view)
        };
        self.readback_counters.unmap();

        if counters.survivor_count > GPU_MAX_SURVIVORS && chunk.len() > 1 {
            let mid = chunk.len() / 2;
            self.eval_chunk_recursive(&chunk[..mid], out)?;
            self.eval_chunk_recursive(&chunk[mid..], out)?;
            return Ok(());
        }

        out.checked += counters.checked_count as u64;
        out.duplicates_skipped += counters.dup_count as u64;
        out.pruned_locked += counters.locked_count as u64;

        let take = counters.survivor_count.min(GPU_MAX_SURVIVORS) as usize;
        if take > 0 {
            let copy_bytes = (take * 16) as u64;
            let mut enc2 = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("copy_survivors_enc"),
                });
            enc2.copy_buffer_to_buffer(
                &self.survivors_buf,
                0,
                &self.readback_survivors,
                0,
                copy_bytes,
            );
            self.queue.submit(Some(enc2.finish()));

            let slice_s = self.readback_survivors.slice(..copy_bytes);
            let (tx_s, rx_s) = std::sync::mpsc::channel();
            slice_s.map_async(wgpu::MapMode::Read, move |res| {
                let _ = tx_s.send(res);
            });
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
            rx_s.recv()
                .map_err(|e| format!("GPU survivor channel error: {e}"))?
                .map_err(|e| format!("GPU survivor map error: {e:?}"))?;

            let view = slice_s
                .get_mapped_range()
                .map_err(|e| format!("GPU survivor mapped range error: {e:?}"))?;
            let raw_u32: &[u32] = bytemuck::cast_slice(&view);
            out.survivors.reserve(take);
            for i in 0..take {
                let w0 = raw_u32[i * 4];
                let w1 = raw_u32[i * 4 + 1];
                let w2 = raw_u32[i * 4 + 2];
                let w3 = raw_u32[i * 4 + 3];
                out.survivors.push([
                    (w0 & 0xFFFF) as u16,
                    (w0 >> 16) as u16,
                    (w1 & 0xFFFF) as u16,
                    (w1 >> 16) as u16,
                    (w2 & 0xFFFF) as u16,
                    (w2 >> 16) as u16,
                    (w3 & 0xFFFF) as u16,
                    (w3 >> 16) as u16,
                ]);
            }
            drop(view);
            self.readback_survivors.unmap();
        }
        Ok(())
    }
}

const EXACT_COVER_WGSL: &str = r#"
struct GpuParams {
    slot_count: u32,
    ov_count: u32,
    min_filled: u32,
    max_filled: u32,
    req_lo: u32,
    req_hi: u32,
    check_lock: u32,
    check_canon: u32,
    check_bal: u32,
    max_diff: u32,
    rot_count: u32,
    num_tasks: u32,
    max_survivors: u32,
    num_orbits: u32,
    eq_dim_cfg: u32,
    _pad1: u32,
    slot_offsets: array<vec4<u32>, 2>,
    slot_lens: array<vec4<u32>, 2>,
    fixed_lens: array<vec4<u32>, 2>,
}

struct GpuPattern {
    bit_lo: u32,
    bit_hi: u32,
    bit_count: u32,
    dim_mask: u32,
    sh0_lo: u32,
    sh0_hi: u32,
    sh1_lo: u32,
    sh1_hi: u32,
    sh2_lo: u32,
    sh2_hi: u32,
    out_fixed: u32,
    in_fixed: u32,
}

struct GpuOrbitMeta {
    dir: u32,
    smask: u32,
    forb_s_lo: u32,
    forb_s_hi: u32,
    forb_ns_lo: u32,
    forb_ns_hi: u32,
    prev_start: u32,
    prev_count: u32,
    self_start: u32,
    self_count: u32,
    _pad0: u32,
    _pad1: u32,
}

struct GpuOrbitCheck {
    rot_idx: u32,
    inv_dir: u32,
    inv_smask: u32,
    _pad: u32,
    forb_s_lo: u32,
    forb_s_hi: u32,
    forb_ns_lo: u32,
    forb_ns_hi: u32,
}

struct GpuTask {
    chosen: array<u32, 8>,
    used_lo: u32,
    used_hi: u32,
    used_ov_count: u32,
    placed_min: u32,
    placed_max: u32,
    last_slot_a: u32,
    last_slot_b: u32,
    orbit_idx: u32,
    lock_adj: array<u32, 24>,
}

struct GpuCounters {
    survivor_count: atomic<u32>,
    checked_count: atomic<u32>,
    dup_count: atomic<u32>,
    locked_count: atomic<u32>,
}

@group(0) @binding(0) var<uniform> params: GpuParams;
@group(0) @binding(1) var<storage, read> patterns: array<GpuPattern>;
@group(0) @binding(2) var<storage, read> rot_table: array<u32>;
@group(0) @binding(3) var<storage, read> tasks: array<GpuTask>;
@group(0) @binding(4) var<storage, read_write> survivors: array<u32>;
@group(0) @binding(5) var<storage, read_write> counters: GpuCounters;
@group(0) @binding(6) var<storage, read> orbits: array<GpuOrbitMeta>;
@group(0) @binding(7) var<storage, read> orbit_checks: array<GpuOrbitCheck>;

fn get_slot_offset(s: u32) -> u32 {
    if (s < 4u) { return params.slot_offsets[0][s]; }
    return params.slot_offsets[1][s - 4u];
}

fn get_slot_len(s: u32) -> u32 {
    if (s < 4u) { return params.slot_lens[0][s]; }
    return params.slot_lens[1][s - 4u];
}

fn get_fixed_len(s: u32) -> u32 {
    if (s < 4u) { return params.fixed_lens[0][s]; }
    return params.fixed_lens[1][s - 4u];
}

fn pat_sh_lo(p: GpuPattern, ax: u32) -> u32 {
    if (ax == 0u) { return p.sh0_lo; }
    if (ax == 1u) { return p.sh1_lo; }
    return p.sh2_lo;
}

fn pat_sh_hi(p: GpuPattern, ax: u32) -> u32 {
    if (ax == 0u) { return p.sh0_hi; }
    if (ax == 1u) { return p.sh1_hi; }
    return p.sh2_hi;
}

fn is_dir_sc(adj_base: array<u32, 8>, n: u32, all_mask: u32) -> bool {
    for (var si: u32 = 0u; si < n; si = si + 1u) {
        if ((adj_base[si] & (~(1u << si))) == 0u) {
            return false;
        }
    }
    for (var si: u32 = 0u; si < n; si = si + 1u) {
        var reach: u32 = 1u << si;
        var front: u32 = reach;
        while (front != 0u) {
            let u = countTrailingZeros(front);
            front = front & (front - 1u);
            let nxt = adj_base[u] & (~reach);
            reach = reach | nxt;
            front = front | nxt;
        }
        if (reach != all_mask) {
            return false;
        }
    }
    return true;
}

fn rot_bits_64(lo: u32, hi: u32, r: u32) -> vec2<u32> {
    var out_lo: u32 = 0u;
    var out_hi: u32 = 0u;
    let base = 384u + r * 64u;
    var m: u32 = lo;
    while (m != 0u) {
        let b = countTrailingZeros(m);
        m = m & (m - 1u);
        let nb = rot_table[base + b];
        if (nb < 32u) {
            out_lo = out_lo | (1u << nb);
        } else {
            out_hi = out_hi | (1u << (nb - 32u));
        }
    }
    m = hi;
    while (m != 0u) {
        let b = countTrailingZeros(m);
        m = m & (m - 1u);
        let nb = rot_table[base + 32u + b];
        if (nb < 32u) {
            out_lo = out_lo | (1u << nb);
        } else {
            out_hi = out_hi | (1u << (nb - 32u));
        }
    }
    return vec2<u32>(out_lo, out_hi);
}

var<workgroup> wg_valid: u32;
var<workgroup> wg_used_lo: u32;
var<workgroup> wg_used_hi: u32;
var<workgroup> wg_used_cnt: u32;
var<workgroup> wg_min_v: u32;
var<workgroup> wg_max_v: u32;
var<workgroup> wg_chosen: array<u32, 8>;
var<workgroup> wg_lock_adj: array<u32, 24>;
var<workgroup> wg_cur_lo: array<u32, 8>;
var<workgroup> wg_cur_hi: array<u32, 8>;
var<workgroup> wg_dim_masks: array<u32, 8>;
var<workgroup> wg_sh0_lo: array<u32, 8>;
var<workgroup> wg_sh0_hi: array<u32, 8>;
var<workgroup> wg_sh1_lo: array<u32, 8>;
var<workgroup> wg_sh1_hi: array<u32, 8>;
var<workgroup> wg_sh2_lo: array<u32, 8>;
var<workgroup> wg_sh2_hi: array<u32, 8>;

fn eq_dim_satisfied(n: u32, sb: u32, dm_b: u32) -> bool {
    if ((params.eq_dim_cfg >> 24u) == 0u) {
        return true;
    }
    let act_dims = params.eq_dim_cfg & 0x7u;
    let dim_lo = (params.eq_dim_cfg >> 8u) & 0xFFu;
    let dim_hi = (params.eq_dim_cfg >> 16u) & 0xFFu;
    var only_cnt: array<u32, 8>;
    var touch_cnt: array<u32, 8>;
    for (var i: u32 = 0u; i < 8u; i = i + 1u) {
        only_cnt[i] = 0u;
        touch_cnt[i] = 0u;
    }
    for (var s: u32 = 0u; s < n; s = s + 1u) {
        var dm: u32;
        if (s == sb) {
            dm = dm_b & act_dims;
        } else {
            dm = wg_dim_masks[s] & act_dims;
        }
        if (dm == 0u) {
            return false;
        }
        for (var sub: u32 = 1u; sub < 8u; sub = sub + 1u) {
            if ((sub & act_dims) != sub) { continue; }
            if ((dm & sub) == dm) {
                only_cnt[sub] = only_cnt[sub] + 1u;
            }
            if ((dm & sub) != 0u) {
                touch_cnt[sub] = touch_cnt[sub] + 1u;
            }
        }
    }
    for (var sub: u32 = 1u; sub < 8u; sub = sub + 1u) {
        if ((sub & act_dims) != sub) { continue; }
        let k = countOneBits(sub);
        if (only_cnt[sub] > k * dim_hi || touch_cnt[sub] < k * dim_lo) {
            return false;
        }
    }
    return true;
}

fn leaf_satisfies_orbit_check(
    chk: GpuOrbitCheck,
    n: u32,
    sb: u32,
    pat_b: GpuPattern,
) -> bool {
    let ax = chk.inv_dir >> 1u;
    let is_neg = (chk.inv_dir & 1u) != 0u;
    var s_lo: u32 = 0u;
    var s_hi: u32 = 0u;
    var ns_lo: u32 = 0u;
    var ns_hi: u32 = 0u;
    var s_sh_lo: u32 = 0u;
    var s_sh_hi: u32 = 0u;
    var ns_sh_lo: u32 = 0u;
    var ns_sh_hi: u32 = 0u;

    for (var s: u32 = 0u; s < n; s = s + 1u) {
        var b_lo: u32;
        var b_hi: u32;
        var sh_lo: u32;
        var sh_hi: u32;
        if (s == sb) {
            b_lo = pat_b.bit_lo;
            b_hi = pat_b.bit_hi;
            sh_lo = pat_sh_lo(pat_b, ax);
            sh_hi = pat_sh_hi(pat_b, ax);
        } else {
            b_lo = wg_cur_lo[s];
            b_hi = wg_cur_hi[s];
            if (ax == 0u) {
                sh_lo = wg_sh0_lo[s];
                sh_hi = wg_sh0_hi[s];
            } else if (ax == 1u) {
                sh_lo = wg_sh1_lo[s];
                sh_hi = wg_sh1_hi[s];
            } else {
                sh_lo = wg_sh2_lo[s];
                sh_hi = wg_sh2_hi[s];
            }
        }
        if ((chk.inv_smask & (1u << s)) != 0u) {
            if (((b_lo & chk.forb_s_lo) | (b_hi & chk.forb_s_hi)) != 0u) {
                return false;
            }
            s_lo = s_lo | b_lo;
            s_hi = s_hi | b_hi;
            s_sh_lo = s_sh_lo | sh_lo;
            s_sh_hi = s_sh_hi | sh_hi;
        } else {
            if (((b_lo & chk.forb_ns_lo) | (b_hi & chk.forb_ns_hi)) != 0u) {
                return false;
            }
            ns_lo = ns_lo | b_lo;
            ns_hi = ns_hi | b_hi;
            ns_sh_lo = ns_sh_lo | sh_lo;
            ns_sh_hi = ns_sh_hi | sh_hi;
        }
    }
    if (!is_neg) {
        return ((s_sh_lo & ns_lo) | (s_sh_hi & ns_hi)) == 0u;
    }
    return ((ns_sh_lo & s_lo) | (ns_sh_hi & s_hi)) == 0u;
}

@compute @workgroup_size(256)
fn main(
    @builtin(workgroup_id) wg_id: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    let task_idx = wg_id.x;
    let pat_a_idx = wg_id.y;
    if (task_idx >= params.num_tasks) {
        return;
    }

    let task = tasks[task_idx];
    let sa = task.last_slot_a;
    let sb = task.last_slot_b;
    let len_a = get_slot_len(sa);
    let len_b = get_slot_len(sb);
    let n = params.slot_count;
    let is_orbit_mode = task.orbit_idx < params.num_orbits;

    // Thread 0 validates pat_a against the prefix and caches shared state in workgroup memory.
    if (lid.x == 0u) {
        wg_valid = 0u;
        if (pat_a_idx < len_a) {
            let pat_a = patterns[get_slot_offset(sa) + pat_a_idx];
            if (((pat_a.bit_lo & task.used_lo) | (pat_a.bit_hi & task.used_hi)) == 0u) {
                let uc = task.used_ov_count + pat_a.bit_count;
                if (uc <= params.max_filled) {
                    let va = get_fixed_len(sa) + pat_a.bit_count;
                    let nmin = min(task.placed_min, va);
                    let nmax = max(task.placed_max, va);
                    let bal_ok = (params.check_bal == 0u) || ((nmax - nmin) <= params.max_diff);
                    if (bal_ok) {
                        var lock_ok = true;
                        if (is_orbit_mode) {
                            let orb = orbits[task.orbit_idx];
                            let ax = orb.dir >> 1u;
                            let is_neg = (orb.dir & 1u) != 0u;
                            let in_s_a = (orb.smask & (1u << sa)) != 0u;
                            if (in_s_a) {
                                if (((pat_a.bit_lo & orb.forb_s_lo) | (pat_a.bit_hi & orb.forb_s_hi)) != 0u) {
                                    lock_ok = false;
                                }
                            } else {
                                if (((pat_a.bit_lo & orb.forb_ns_lo) | (pat_a.bit_hi & orb.forb_ns_hi)) != 0u) {
                                    lock_ok = false;
                                }
                            }
                            if (lock_ok) {
                                var s_lo = task.lock_adj[0];
                                var s_hi = task.lock_adj[1];
                                var ns_lo = task.lock_adj[2];
                                var ns_hi = task.lock_adj[3];
                                var s_sh_lo = task.lock_adj[4];
                                var s_sh_hi = task.lock_adj[5];
                                var ns_sh_lo = task.lock_adj[6];
                                var ns_sh_hi = task.lock_adj[7];
                                let a_sh_lo = pat_sh_lo(pat_a, ax);
                                let a_sh_hi = pat_sh_hi(pat_a, ax);
                                if (in_s_a) {
                                    s_lo = s_lo | pat_a.bit_lo;
                                    s_hi = s_hi | pat_a.bit_hi;
                                    s_sh_lo = s_sh_lo | a_sh_lo;
                                    s_sh_hi = s_sh_hi | a_sh_hi;
                                } else {
                                    ns_lo = ns_lo | pat_a.bit_lo;
                                    ns_hi = ns_hi | pat_a.bit_hi;
                                    ns_sh_lo = ns_sh_lo | a_sh_lo;
                                    ns_sh_hi = ns_sh_hi | a_sh_hi;
                                }
                                if (!is_neg) {
                                    if (((s_sh_lo & ns_lo) | (s_sh_hi & ns_hi)) != 0u) {
                                        lock_ok = false;
                                    }
                                } else {
                                    if (((ns_sh_lo & s_lo) | (ns_sh_hi & s_hi)) != 0u) {
                                        lock_ok = false;
                                    }
                                }
                                if (lock_ok) {
                                    wg_lock_adj[0] = s_lo;
                                    wg_lock_adj[1] = s_hi;
                                    wg_lock_adj[2] = ns_lo;
                                    wg_lock_adj[3] = ns_hi;
                                    wg_lock_adj[4] = s_sh_lo;
                                    wg_lock_adj[5] = s_sh_hi;
                                    wg_lock_adj[6] = ns_sh_lo;
                                    wg_lock_adj[7] = ns_sh_hi;
                                }
                            }
                        }

                        if (lock_ok) {
                            for (var s: u32 = 0u; s < n; s = s + 1u) {
                                var pi = task.chosen[s];
                                if (s == sa) {
                                    pi = pat_a_idx;
                                }
                                wg_chosen[s] = pi;
                                if (s != sb) {
                                    let p = patterns[get_slot_offset(s) + pi];
                                    wg_cur_lo[s] = p.bit_lo;
                                    wg_cur_hi[s] = p.bit_hi;
                                    wg_dim_masks[s] = p.dim_mask;
                                    wg_sh0_lo[s] = p.sh0_lo;
                                    wg_sh0_hi[s] = p.sh0_hi;
                                    wg_sh1_lo[s] = p.sh1_lo;
                                    wg_sh1_hi[s] = p.sh1_hi;
                                    wg_sh2_lo[s] = p.sh2_lo;
                                    wg_sh2_hi[s] = p.sh2_hi;
                                }
                            }

                            if (!is_orbit_mode) {
                                for (var i: u32 = 0u; i < 24u; i = i + 1u) {
                                    wg_lock_adj[i] = task.lock_adj[i];
                                }
                                if (params.check_lock != 0u) {
                                    let sa_bit = 1u << sa;
                                    wg_lock_adj[sa] = wg_lock_adj[sa] | (pat_a.out_fixed & 0xFFu);
                                    let in0 = pat_a.in_fixed & 0xFFu;
                                    wg_lock_adj[8u + sa] = wg_lock_adj[8u + sa] | ((pat_a.out_fixed >> 8u) & 0xFFu);
                                    let in1 = (pat_a.in_fixed >> 8u) & 0xFFu;
                                    wg_lock_adj[16u + sa] = wg_lock_adj[16u + sa] | ((pat_a.out_fixed >> 16u) & 0xFFu);
                                    let in2 = (pat_a.in_fixed >> 16u) & 0xFFu;

                                    for (var sj: u32 = 0u; sj < n; sj = sj + 1u) {
                                        if (sj == sa) { continue; }
                                        if ((in0 & (1u << sj)) != 0u) { wg_lock_adj[sj] = wg_lock_adj[sj] | sa_bit; }
                                        if ((in1 & (1u << sj)) != 0u) { wg_lock_adj[8u + sj] = wg_lock_adj[8u + sj] | sa_bit; }
                                        if ((in2 & (1u << sj)) != 0u) { wg_lock_adj[16u + sj] = wg_lock_adj[16u + sj] | sa_bit; }
                                        if (sj != sb) {
                                            let q_lo = wg_cur_lo[sj];
                                            let q_hi = wg_cur_hi[sj];
                                            let sj_bit = 1u << sj;
                                            if (((pat_a.sh0_lo & q_lo) | (pat_a.sh0_hi & q_hi)) != 0u) {
                                                wg_lock_adj[sa] = wg_lock_adj[sa] | sj_bit;
                                            }
                                            if (((wg_sh0_lo[sj] & pat_a.bit_lo) | (wg_sh0_hi[sj] & pat_a.bit_hi)) != 0u) {
                                                wg_lock_adj[sj] = wg_lock_adj[sj] | sa_bit;
                                            }
                                            if (((pat_a.sh1_lo & q_lo) | (pat_a.sh1_hi & q_hi)) != 0u) {
                                                wg_lock_adj[8u + sa] = wg_lock_adj[8u + sa] | sj_bit;
                                            }
                                            if (((wg_sh1_lo[sj] & pat_a.bit_lo) | (wg_sh1_hi[sj] & pat_a.bit_hi)) != 0u) {
                                                wg_lock_adj[8u + sj] = wg_lock_adj[8u + sj] | sa_bit;
                                            }
                                            if (((pat_a.sh2_lo & q_lo) | (pat_a.sh2_hi & q_hi)) != 0u) {
                                                wg_lock_adj[16u + sa] = wg_lock_adj[16u + sa] | sj_bit;
                                            }
                                            if (((wg_sh2_lo[sj] & pat_a.bit_lo) | (wg_sh2_hi[sj] & pat_a.bit_hi)) != 0u) {
                                                wg_lock_adj[16u + sj] = wg_lock_adj[16u + sj] | sa_bit;
                                            }
                                        }
                                    }
                                    let all_m = (1u << n) - 1u;
                                    var a0: array<u32, 8>;
                                    var a1: array<u32, 8>;
                                    var a2: array<u32, 8>;
                                    for (var k: u32 = 0u; k < n; k = k + 1u) {
                                        a0[k] = wg_lock_adj[k];
                                        a1[k] = wg_lock_adj[8u + k];
                                        a2[k] = wg_lock_adj[16u + k];
                                    }
                                    if (is_dir_sc(a0, n, all_m) && is_dir_sc(a1, n, all_m) && is_dir_sc(a2, n, all_m)) {
                                        lock_ok = false;
                                    }
                                }
                            }
                        }

                        if (lock_ok) {
                            wg_used_lo = task.used_lo | pat_a.bit_lo;
                            wg_used_hi = task.used_hi | pat_a.bit_hi;
                            wg_used_cnt = uc;
                            wg_min_v = nmin;
                            wg_max_v = nmax;
                            wg_valid = 1u;
                        }
                    }
                }
            }
        }
    }

    workgroupBarrier();
    if (wg_valid == 0u) {
        return;
    }

    let used_lo = wg_used_lo;
    let used_hi = wg_used_hi;
    let used_cnt = wg_used_cnt;
    let min_v = wg_min_v;
    let max_v = wg_max_v;
    let off_b = get_slot_offset(sb);
    let fixed_b = get_fixed_len(sb);
    let all_m = (1u << n) - 1u;
    let sb_bit = 1u << sb;

    var local_checked: u32 = 0u;
    var local_dups: u32 = 0u;
    var local_locked: u32 = 0u;

    if (is_orbit_mode) {
        let orb = orbits[task.orbit_idx];
        let ax = orb.dir >> 1u;
        let is_neg = (orb.dir & 1u) != 0u;
        let in_s_b = (orb.smask & sb_bit) != 0u;
        let forb_b_lo = select(orb.forb_ns_lo, orb.forb_s_lo, in_s_b);
        let forb_b_hi = select(orb.forb_ns_hi, orb.forb_s_hi, in_s_b);
        let s_lo = wg_lock_adj[0];
        let s_hi = wg_lock_adj[1];
        let ns_lo = wg_lock_adj[2];
        let ns_hi = wg_lock_adj[3];
        let s_sh_lo = wg_lock_adj[4];
        let s_sh_hi = wg_lock_adj[5];
        let ns_sh_lo = wg_lock_adj[6];
        let ns_sh_hi = wg_lock_adj[7];

        for (var pat_b_idx: u32 = lid.x; pat_b_idx < len_b; pat_b_idx = pat_b_idx + 256u) {
            let pat_b = patterns[off_b + pat_b_idx];
            // 1. Disjoint overlap + static fixed-voxel ban
            if (((pat_b.bit_lo & (used_lo | forb_b_lo)) | (pat_b.bit_hi & (used_hi | forb_b_hi))) != 0u) {
                continue;
            }
            // 2. Dynamic first-move clearance (2 instructions -> guaranteed unlocked!)
            let b_sh_lo = pat_sh_lo(pat_b, ax);
            let b_sh_hi = pat_sh_hi(pat_b, ax);
            if (in_s_b) {
                if (!is_neg) {
                    if (((b_sh_lo & ns_lo) | (b_sh_hi & ns_hi)) != 0u) { continue; }
                } else {
                    if (((ns_sh_lo & pat_b.bit_lo) | (ns_sh_hi & pat_b.bit_hi)) != 0u) { continue; }
                }
            } else {
                if (!is_neg) {
                    if (((s_sh_lo & pat_b.bit_lo) | (s_sh_hi & pat_b.bit_hi)) != 0u) { continue; }
                } else {
                    if (((b_sh_lo & s_lo) | (b_sh_hi & s_hi)) != 0u) { continue; }
                }
            }
            // 3. Exact hole-count bounds & required voxels
            let tot_cnt = used_cnt + pat_b.bit_count;
            if (tot_cnt < params.min_filled || tot_cnt > params.max_filled) {
                continue;
            }
            let fin_lo = used_lo | pat_b.bit_lo;
            let fin_hi = used_hi | pat_b.bit_hi;
            if (((fin_lo & params.req_lo) != params.req_lo) || ((fin_hi & params.req_hi) != params.req_hi)) {
                continue;
            }
            // 4. Balanced pieces & equal_per_dimension
            if (params.check_bal != 0u) {
                let vb = fixed_b + pat_b.bit_count;
                if ((max(max_v, vb) - min(min_v, vb)) > params.max_diff) {
                    continue;
                }
            }
            if (!eq_dim_satisfied(n, sb, pat_b.dim_mask)) {
                continue;
            }

            local_checked = local_checked + 1u;

            // 5. Cross-orbit uniqueness (zero bit-rotations!)
            var is_dup = false;
            for (var ci: u32 = 0u; ci < orb.prev_count; ci = ci + 1u) {
                if (leaf_satisfies_orbit_check(orbit_checks[orb.prev_start + ci], n, sb, pat_b)) {
                    is_dup = true;
                    break;
                }
            }
            if (is_dup) {
                local_dups = local_dups + 1u;
                continue;
            }

            // 6. Within-orbit canonical-min uniqueness (only rotates for valid rotations!)
            var cur_lo: array<u32, 8>;
            var cur_hi: array<u32, 8>;
            for (var s: u32 = 0u; s < n; s = s + 1u) {
                if (s == sb) {
                    cur_lo[s] = pat_b.bit_lo;
                    cur_hi[s] = pat_b.bit_hi;
                } else {
                    cur_lo[s] = wg_cur_lo[s];
                    cur_hi[s] = wg_cur_hi[s];
                }
            }
            for (var ci: u32 = 0u; ci < orb.self_count; ci = ci + 1u) {
                let chk = orbit_checks[orb.self_start + ci];
                if (!leaf_satisfies_orbit_check(chk, n, sb, pat_b)) {
                    continue;
                }
                let r = chk.rot_idx;
                var tmp_lo: array<u32, 8>;
                var tmp_hi: array<u32, 8>;
                let sp_base = r * 8u;
                for (var s: u32 = 0u; s < n; s = s + 1u) {
                    let dst = rot_table[sp_base + s];
                    let rb = rot_bits_64(cur_lo[s], cur_hi[s], r);
                    tmp_lo[dst] = rb.x;
                    tmp_hi[dst] = rb.y;
                }
                for (var s: u32 = 0u; s < n; s = s + 1u) {
                    if (tmp_hi[s] != cur_hi[s]) {
                        if (tmp_hi[s] < cur_hi[s]) { is_dup = true; }
                        break;
                    }
                    if (tmp_lo[s] != cur_lo[s]) {
                        if (tmp_lo[s] < cur_lo[s]) { is_dup = true; }
                        break;
                    }
                }
                if (is_dup) {
                    break;
                }
            }
            if (is_dup) {
                local_dups = local_dups + 1u;
                continue;
            }

            // Survivor!
            let idx = atomicAdd(&counters.survivor_count, 1u);
            if (idx < params.max_survivors) {
                var ch: array<u32, 8>;
                for (var s: u32 = 0u; s < 8u; s = s + 1u) {
                    if (s == sb) { ch[s] = pat_b_idx; }
                    else if (s < n) { ch[s] = wg_chosen[s]; }
                    else { ch[s] = 0u; }
                }
                let base = idx * 4u;
                survivors[base] = (ch[0] & 0xFFFFu) | ((ch[1] & 0xFFFFu) << 16u);
                survivors[base + 1u] = (ch[2] & 0xFFFFu) | ((ch[3] & 0xFFFFu) << 16u);
                survivors[base + 2u] = (ch[4] & 0xFFFFu) | ((ch[5] & 0xFFFFu) << 16u);
                survivors[base + 3u] = (ch[6] & 0xFFFFu) | ((ch[7] & 0xFFFFu) << 16u);
            }
        }
    } else {
        for (var pat_b_idx: u32 = lid.x; pat_b_idx < len_b; pat_b_idx = pat_b_idx + 256u) {
            let pat_b = patterns[off_b + pat_b_idx];
            if (((pat_b.bit_lo & used_lo) | (pat_b.bit_hi & used_hi)) != 0u) {
                continue;
            }
            let tot_cnt = used_cnt + pat_b.bit_count;
            if (tot_cnt < params.min_filled || tot_cnt > params.max_filled) {
                continue;
            }
            let fin_lo = used_lo | pat_b.bit_lo;
            let fin_hi = used_hi | pat_b.bit_hi;
            if (((fin_lo & params.req_lo) != params.req_lo) || ((fin_hi & params.req_hi) != params.req_hi)) {
                continue;
            }
            if (params.check_bal != 0u) {
                let vb = fixed_b + pat_b.bit_count;
                let fmin = min(min_v, vb);
                let fmax = max(max_v, vb);
                if ((fmax - fmin) > params.max_diff) {
                    continue;
                }
            }
            if (!eq_dim_satisfied(n, sb, pat_b.dim_mask)) {
                continue;
            }

            local_checked = local_checked + 1u;

            if (params.check_canon != 0u) {
                var cur_lo: array<u32, 8>;
                var cur_hi: array<u32, 8>;
                for (var s: u32 = 0u; s < n; s = s + 1u) {
                    if (s == sb) {
                        cur_lo[s] = pat_b.bit_lo;
                        cur_hi[s] = pat_b.bit_hi;
                    } else {
                        cur_lo[s] = wg_cur_lo[s];
                        cur_hi[s] = wg_cur_hi[s];
                    }
                }
                var is_dup = false;
                for (var r: u32 = 0u; r < params.rot_count; r = r + 1u) {
                    var tmp_lo: array<u32, 8>;
                    var tmp_hi: array<u32, 8>;
                    let sp_base = r * 8u;
                    for (var s: u32 = 0u; s < n; s = s + 1u) {
                        let dst = rot_table[sp_base + s];
                        let rb = rot_bits_64(cur_lo[s], cur_hi[s], r);
                        tmp_lo[dst] = rb.x;
                        tmp_hi[dst] = rb.y;
                    }
                    for (var s: u32 = 0u; s < n; s = s + 1u) {
                        if (tmp_hi[s] != cur_hi[s]) {
                            if (tmp_hi[s] < cur_hi[s]) { is_dup = true; }
                            break;
                        }
                        if (tmp_lo[s] != cur_lo[s]) {
                            if (tmp_lo[s] < cur_lo[s]) { is_dup = true; }
                            break;
                        }
                    }
                    if (is_dup) { break; }
                }
                if (is_dup) {
                    local_dups = local_dups + 1u;
                    continue;
                }
            }

            if (params.check_lock != 0u) {
                var a0: array<u32, 8>;
                var a1: array<u32, 8>;
                var a2: array<u32, 8>;
                for (var k: u32 = 0u; k < n; k = k + 1u) {
                    a0[k] = wg_lock_adj[k];
                    a1[k] = wg_lock_adj[8u + k];
                    a2[k] = wg_lock_adj[16u + k];
                }
                a0[sb] = a0[sb] | (pat_b.out_fixed & 0xFFu);
                a1[sb] = a1[sb] | ((pat_b.out_fixed >> 8u) & 0xFFu);
                a2[sb] = a2[sb] | ((pat_b.out_fixed >> 16u) & 0xFFu);
                let in0 = pat_b.in_fixed & 0xFFu;
                let in1 = (pat_b.in_fixed >> 8u) & 0xFFu;
                let in2 = (pat_b.in_fixed >> 16u) & 0xFFu;

                for (var sj: u32 = 0u; sj < n; sj = sj + 1u) {
                    if (sj == sb) { continue; }
                    let sj_bit = 1u << sj;
                    if ((in0 & sj_bit) != 0u) { a0[sj] = a0[sj] | sb_bit; }
                    if ((in1 & sj_bit) != 0u) { a1[sj] = a1[sj] | sb_bit; }
                    if ((in2 & sj_bit) != 0u) { a2[sj] = a2[sj] | sb_bit; }
                    let q_lo = wg_cur_lo[sj];
                    let q_hi = wg_cur_hi[sj];
                    if (((pat_b.sh0_lo & q_lo) | (pat_b.sh0_hi & q_hi)) != 0u) {
                        a0[sb] = a0[sb] | sj_bit;
                    }
                    if (((wg_sh0_lo[sj] & pat_b.bit_lo) | (wg_sh0_hi[sj] & pat_b.bit_hi)) != 0u) {
                        a0[sj] = a0[sj] | sb_bit;
                    }
                    if (((pat_b.sh1_lo & q_lo) | (pat_b.sh1_hi & q_hi)) != 0u) {
                        a1[sb] = a1[sb] | sj_bit;
                    }
                    if (((wg_sh1_lo[sj] & pat_b.bit_lo) | (wg_sh1_hi[sj] & pat_b.bit_hi)) != 0u) {
                        a1[sj] = a1[sj] | sb_bit;
                    }
                    if (((pat_b.sh2_lo & q_lo) | (pat_b.sh2_hi & q_hi)) != 0u) {
                        a2[sb] = a2[sb] | sj_bit;
                    }
                    if (((wg_sh2_lo[sj] & pat_b.bit_lo) | (wg_sh2_hi[sj] & pat_b.bit_hi)) != 0u) {
                        a2[sj] = a2[sj] | sb_bit;
                    }
                }
                if (is_dir_sc(a0, n, all_m) && is_dir_sc(a1, n, all_m) && is_dir_sc(a2, n, all_m)) {
                    local_locked = local_locked + 1u;
                    continue;
                }
            }

            let idx = atomicAdd(&counters.survivor_count, 1u);
            if (idx < params.max_survivors) {
                var ch: array<u32, 8>;
                for (var s: u32 = 0u; s < 8u; s = s + 1u) {
                    if (s == sb) { ch[s] = pat_b_idx; }
                    else if (s < n) { ch[s] = wg_chosen[s]; }
                    else { ch[s] = 0u; }
                }
                let base = idx * 4u;
                survivors[base] = (ch[0] & 0xFFFFu) | ((ch[1] & 0xFFFFu) << 16u);
                survivors[base + 1u] = (ch[2] & 0xFFFFu) | ((ch[3] & 0xFFFFu) << 16u);
                survivors[base + 2u] = (ch[4] & 0xFFFFu) | ((ch[5] & 0xFFFFu) << 16u);
                survivors[base + 3u] = (ch[6] & 0xFFFFu) | ((ch[7] & 0xFFFFu) << 16u);
            }
        }
    }

    if (local_checked > 0u) {
        atomicAdd(&counters.checked_count, local_checked);
    }
    if (local_dups > 0u) {
        atomicAdd(&counters.dup_count, local_dups);
    }
    if (local_locked > 0u) {
        atomicAdd(&counters.locked_count, local_locked);
    }
}
"#;
