use std::collections::HashSet;

/// Legacy engine constants from `PuzzDef.pas`.
pub const OUT_OF_PUZ_POS: i16 = 41;
pub const SOLVE_ENGINE_VERSION: i32 = 3;
pub const MAX_MOVES_PER_PIECE: usize = 10_000;
pub const MAX_SOLUTION_STEPS_TOTAL: usize = 250;
pub const MAX_PLACEMENTS: usize = 2_000;
pub const MAX_PIECES: usize = 64;
pub const MAX_DIM: usize = 32;
pub const MAX_DATA_SIZE: usize = MAX_DIM * MAX_DIM * MAX_DIM;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Int3D {
    pub x: i16,
    pub y: i16,
    pub z: i16,
}

impl Int3D {
    pub const ZERO: Int3D = Int3D { x: 0, y: 0, z: 0 };

    #[inline]
    pub const fn new(x: i16, y: i16, z: i16) -> Self {
        Self { x, y, z }
    }

    #[inline]
    pub fn add(self, other: Int3D) -> Int3D {
        Int3D::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }

    #[inline]
    pub fn sub(self, other: Int3D) -> Int3D {
        Int3D::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}

/// 3D voxel grid stored in row-major X-fastest layout:
/// `offset(x, y, z) = max.x * (max.y * z + y) + x`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VoxelGrid {
    pub max: Int3D,
    pub data: Vec<u8>,
}

impl VoxelGrid {
    pub fn new(max: Int3D) -> Self {
        let len = Self::calc_size(max);
        Self {
            max,
            data: vec![0; len],
        }
    }

    #[inline]
    pub fn calc_size(max: Int3D) -> usize {
        if max.x <= 0 || max.y <= 0 || max.z <= 0 {
            0
        } else {
            (max.x as usize) * (max.y as usize) * (max.z as usize)
        }
    }

    #[inline]
    pub fn data_size(&self) -> usize {
        self.data.len()
    }

    #[inline]
    pub fn in_bounds(&self, x: i16, y: i16, z: i16) -> bool {
        x >= 0 && x < self.max.x && y >= 0 && y < self.max.y && z >= 0 && z < self.max.z
    }

    #[inline]
    pub fn offset(&self, x: i16, y: i16, z: i16) -> usize {
        offset_for_max(self.max, Int3D::new(x, y, z))
    }

    #[inline]
    pub fn get(&self, x: i16, y: i16, z: i16) -> u8 {
        if self.in_bounds(x, y, z) {
            self.data[self.offset(x, y, z)]
        } else {
            0
        }
    }

    #[inline]
    pub fn set(&mut self, x: i16, y: i16, z: i16, value: u8) {
        if self.in_bounds(x, y, z) {
            let idx = self.offset(x, y, z);
            self.data[idx] = value;
        }
    }

    pub fn clear(&mut self) {
        self.data.fill(0);
    }

    pub fn force_color(&mut self, color: u8) {
        if color != 0 {
            for v in &mut self.data {
                if *v != 0 {
                    *v = color;
                }
            }
        }
    }

    pub fn count_nonzero(&self) -> usize {
        self.data.iter().filter(|&&v| v != 0).count()
    }

    /// Rotate the grid by one of the 24 proper octahedral orientations (`0..24`).
    pub fn rotated(&self, rot: u8) -> VoxelGrid {
        let (_, new_max) = do_rot(rot, Int3D::ZERO, self.max);
        let mut out = VoxelGrid::new(new_max);
        for x in 0..self.max.x {
            for y in 0..self.max.y {
                for z in 0..self.max.z {
                    let v = self.data[offset_for_max(self.max, Int3D::new(x, y, z))];
                    if v != 0 {
                        let (np, _) = do_rot(rot, Int3D::new(x, y, z), self.max);
                        if out.in_bounds(np.x, np.y, np.z) {
                            let dst = offset_for_max(out.max, np);
                            out.data[dst] = v;
                        }
                    }
                }
            }
        }
        out
    }

    /// Mirror along `axis` (`0 = X`, `1 = Y`, `2 = Z`).
    pub fn mirrored(&self, axis: u8) -> VoxelGrid {
        let mut out = VoxelGrid::new(self.max);
        for x in 0..self.max.x {
            for y in 0..self.max.y {
                for z in 0..self.max.z {
                    let v = self.data[offset_for_max(self.max, Int3D::new(x, y, z))];
                    if v != 0 {
                        let np = match axis {
                            0 => Int3D::new(self.max.x - x - 1, y, z),
                            1 => Int3D::new(x, self.max.y - y - 1, z),
                            2 => Int3D::new(x, y, self.max.z - z - 1),
                            _ => Int3D::new(x, y, z),
                        };
                        let dst = offset_for_max(out.max, np);
                        out.data[dst] = v;
                    }
                }
            }
        }
        out
    }

    /// Translate voxels by `(dx, dy, dz)`, clipping outside bounds.
    pub fn moved(&self, dx: i16, dy: i16, dz: i16) -> VoxelGrid {
        let mut out = VoxelGrid::new(self.max);
        for x in 0..self.max.x {
            for y in 0..self.max.y {
                for z in 0..self.max.z {
                    let v = self.data[offset_for_max(self.max, Int3D::new(x, y, z))];
                    if v != 0 {
                        out.set(x + dx, y + dy, z + dz, v);
                    }
                }
            }
        }
        out
    }

    /// Resize grid to `new_max`, preserving overlapping voxels.
    pub fn resized(&self, new_max: Int3D) -> VoxelGrid {
        let mut out = VoxelGrid::new(new_max);
        for x in 0..self.max.x.min(new_max.x) {
            for y in 0..self.max.y.min(new_max.y) {
                for z in 0..self.max.z.min(new_max.z) {
                    out.set(x, y, z, self.get(x, y, z));
                }
            }
        }
        out
    }

    /// Trim empty outer bounding planes. Returns `false` if the grid is empty.
    pub fn trim(&mut self) -> bool {
        let mut found = false;
        let mut min_p = self.max;
        let mut max_p = Int3D::ZERO;

        for x in 0..self.max.x {
            for y in 0..self.max.y {
                for z in 0..self.max.z {
                    if self.get(x, y, z) != 0 {
                        found = true;
                        min_p.x = min_p.x.min(x);
                        min_p.y = min_p.y.min(y);
                        min_p.z = min_p.z.min(z);
                        max_p.x = max_p.x.max(x);
                        max_p.y = max_p.y.max(y);
                        max_p.z = max_p.z.max(z);
                    }
                }
            }
        }

        if !found {
            return false;
        }

        let new_max = Int3D::new(
            max_p.x - min_p.x + 1,
            max_p.y - min_p.y + 1,
            max_p.z - min_p.z + 1,
        );
        let mut trimmed = VoxelGrid::new(new_max);
        for x in 0..new_max.x {
            for y in 0..new_max.y {
                for z in 0..new_max.z {
                    let v = self.get(x + min_p.x, y + min_p.y, z + min_p.z);
                    trimmed.set(x, y, z, v);
                }
            }
        }
        *self = trimmed;
        true
    }

    /// Trim empty outer bounding planes of `self` and apply the exact same crop to `colors`
    /// (if `colors` has the same dimensions as `self`). Returns `false` if `self` is empty.
    pub fn trim_with_colors(&mut self, colors: &mut VoxelGrid) -> bool {
        let mut found = false;
        let mut min_p = self.max;
        let mut max_p = Int3D::ZERO;

        for x in 0..self.max.x {
            for y in 0..self.max.y {
                for z in 0..self.max.z {
                    if self.get(x, y, z) != 0 {
                        found = true;
                        min_p.x = min_p.x.min(x);
                        min_p.y = min_p.y.min(y);
                        min_p.z = min_p.z.min(z);
                        max_p.x = max_p.x.max(x);
                        max_p.y = max_p.y.max(y);
                        max_p.z = max_p.z.max(z);
                    }
                }
            }
        }

        if !found {
            return false;
        }

        let new_max = Int3D::new(
            max_p.x - min_p.x + 1,
            max_p.y - min_p.y + 1,
            max_p.z - min_p.z + 1,
        );
        let mut trimmed = VoxelGrid::new(new_max);
        let has_colors = colors.max == self.max && colors.count_nonzero() > 0;
        let mut trimmed_colors = if has_colors {
            VoxelGrid::new(new_max)
        } else {
            VoxelGrid::default()
        };
        for x in 0..new_max.x {
            for y in 0..new_max.y {
                for z in 0..new_max.z {
                    let v = self.get(x + min_p.x, y + min_p.y, z + min_p.z);
                    trimmed.set(x, y, z, v);
                    if has_colors && v != 0 {
                        let c = colors.get(x + min_p.x, y + min_p.y, z + min_p.z);
                        trimmed_colors.set(x, y, z, c);
                    }
                }
            }
        }
        *self = trimmed;
        if has_colors {
            *colors = trimmed_colors;
        }
        true
    }

    /// Count 6-connected non-zero voxel components (`Count3DObjectFragments`).
    pub fn count_fragments(&self) -> usize {
        let mut visited = vec![false; self.data.len()];
        let mut stack = Vec::new();
        let mut count = 0usize;

        for x in 0..self.max.x {
            for y in 0..self.max.y {
                for z in 0..self.max.z {
                    let idx = self.offset(x, y, z);
                    if self.data[idx] != 0 && !visited[idx] {
                        count += 1;
                        visited[idx] = true;
                        stack.push(Int3D::new(x, y, z));
                        while let Some(p) = stack.pop() {
                            const DIRS: [(i16, i16, i16); 6] = [
                                (1, 0, 0),
                                (-1, 0, 0),
                                (0, 1, 0),
                                (0, -1, 0),
                                (0, 0, 1),
                                (0, 0, -1),
                            ];
                            for (dx, dy, dz) in DIRS {
                                let (nx, ny, nz) = (p.x + dx, p.y + dy, p.z + dz);
                                if self.in_bounds(nx, ny, nz) {
                                    let nidx = self.offset(nx, ny, nz);
                                    if self.data[nidx] != 0 && !visited[nidx] {
                                        visited[nidx] = true;
                                        stack.push(Int3D::new(nx, ny, nz));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        count
    }

    /// Auto-generate default `EdgeObj` shell from `ResultObj` (`TPuzzle.SetDefaultEdgeObj`).
    pub fn default_edge_grid(&self, first_last_only: bool) -> VoxelGrid {
        let mut edge = VoxelGrid::new(self.max);
        let size = edge.data.len();
        let stride_x = self.max.x as usize;
        let stride_xy = (self.max.x as usize) * (self.max.y as usize);

        let mut add_rand = |off: usize| {
            if off < size {
                edge.data[off] = 2;
            }
        };

        // Sweep X
        for z in 0..self.max.z {
            for y in 0..self.max.y {
                let mut prev = 0u8;
                let mut first: Option<usize> = None;
                let mut last: Option<usize> = None;
                for x in 0..self.max.x {
                    let p = offset_for_max(self.max, Int3D::new(x, y, z));
                    let cur = self.data[p];
                    if prev != 0 && cur == 0 {
                        if first_last_only {
                            if first.is_none() {
                                first = Some(p - 1);
                            }
                            last = Some(p - 1);
                        } else {
                            add_rand(p - 1);
                        }
                    }
                    if cur != 0 {
                        if prev == 0 {
                            if first_last_only {
                                if first.is_none() {
                                    first = Some(p);
                                }
                                last = Some(p);
                            } else {
                                add_rand(p);
                            }
                        }
                        if x == self.max.x - 1 {
                            if first_last_only {
                                if first.is_none() {
                                    first = Some(p);
                                }
                                last = Some(p);
                            } else {
                                add_rand(p);
                            }
                        }
                    }
                    prev = cur;
                }
                if first_last_only {
                    if let Some(f) = first {
                        add_rand(f);
                    }
                    if let Some(l) = last {
                        add_rand(l);
                    }
                }
            }
        }

        // Sweep Y
        for z in 0..self.max.z {
            for x in 0..self.max.x {
                let mut prev = 0u8;
                let mut first: Option<usize> = None;
                let mut last: Option<usize> = None;
                for y in 0..self.max.y {
                    let p = offset_for_max(self.max, Int3D::new(x, y, z));
                    let cur = self.data[p];
                    if prev != 0 && cur == 0 {
                        let off = p - stride_x;
                        if first_last_only {
                            if first.is_none() {
                                first = Some(off);
                            }
                            last = Some(off);
                        } else {
                            add_rand(off);
                        }
                    }
                    if cur != 0 {
                        if prev == 0 {
                            if first_last_only {
                                if first.is_none() {
                                    first = Some(p);
                                }
                                last = Some(p);
                            } else {
                                add_rand(p);
                            }
                        }
                        if y == self.max.y - 1 {
                            if first_last_only {
                                if first.is_none() {
                                    first = Some(p);
                                }
                                last = Some(p);
                            } else {
                                add_rand(p);
                            }
                        }
                    }
                    prev = cur;
                }
                if first_last_only {
                    if let Some(f) = first {
                        add_rand(f);
                    }
                    if let Some(l) = last {
                        add_rand(l);
                    }
                }
            }
        }

        // Sweep Z
        for y in 0..self.max.y {
            for x in 0..self.max.x {
                let mut prev = 0u8;
                let mut first: Option<usize> = None;
                let mut last: Option<usize> = None;
                for z in 0..self.max.z {
                    let p = offset_for_max(self.max, Int3D::new(x, y, z));
                    let cur = self.data[p];
                    if prev != 0 && cur == 0 {
                        let off = p - stride_xy;
                        if first_last_only {
                            if first.is_none() {
                                first = Some(off);
                            }
                            last = Some(off);
                        } else {
                            add_rand(off);
                        }
                    }
                    if cur != 0 {
                        if prev == 0 {
                            if first_last_only {
                                if first.is_none() {
                                    first = Some(p);
                                }
                                last = Some(p);
                            } else {
                                add_rand(p);
                            }
                        }
                        if z == self.max.z - 1 {
                            if first_last_only {
                                if first.is_none() {
                                    first = Some(p);
                                }
                                last = Some(p);
                            } else {
                                add_rand(p);
                            }
                        }
                    }
                    prev = cur;
                }
                if first_last_only {
                    if let Some(f) = first {
                        add_rand(f);
                    }
                    if let Some(l) = last {
                        add_rand(l);
                    }
                }
            }
        }

        edge
    }
}

#[inline]
pub fn offset_for_max(max: Int3D, p: Int3D) -> usize {
    let mx = max.x as usize;
    let my = max.y as usize;
    mx * (my * (p.z as usize) + (p.y as usize)) + (p.x as usize)
}

#[inline]
pub fn xyz_from_offset(max: Int3D, offset: usize) -> Int3D {
    let mx = max.x as usize;
    let my = max.y as usize;
    let x = offset % mx;
    let rem = offset / mx;
    let y = rem % my;
    let z = rem / my;
    Int3D::new(x as i16, y as i16, z as i16)
}

/// Exact 24-orientation proper octahedral rotation matching `DoRot` in `Alg/AKTypes.pas:314-364`.
///
/// Returns `(rotated_coord, rotated_max)` for `rot in 0..24`.
pub fn do_rot(rot: u8, input: Int3D, max: Int3D) -> (Int3D, Int3D) {
    #[inline]
    fn rot90(k: u8, xi: i16, yi: i16, xm: i16, ym: i16) -> (i16, i16, i16, i16) {
        match k {
            0 => (xi, yi, xm, ym),
            1 => (ym - 1 - yi, xi, ym, xm),
            2 => (xm - 1 - xi, ym - 1 - yi, xm, ym),
            3 => (yi, xm - 1 - xi, ym, xm),
            _ => unreachable!(),
        }
    }

    debug_assert!(rot < 24, "rotation index must be in 0..24, got {rot}");
    let mut r = rot;
    if r > 19 {
        r += 4;
    }

    let (mut mx, mut my, mut mz) = (max.x, max.y, max.z);
    let (ox, oy);
    (ox, oy, mx, my) = rot90(r % 4, input.x, input.y, mx, my);
    let oz = input.z;

    r /= 4;
    let (iy, iz);
    (iy, iz, my, mz) = rot90(r % 4, oy, oz, my, mz);
    let ix = ox;

    r /= 4;
    let (oz2, ox2);
    (oz2, ox2, mz, mx) = rot90(r % 4, iz, ix, mz, mx);
    let oy2 = iy;

    (Int3D::new(ox2, oy2, oz2), Int3D::new(mx, my, mz))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PiecePlacement {
    pub offset: u16,
    pub rotation: u8,
}

/// Fixed-point saved camera viewpoint for a move-sequence step (exact to 0.001 units/radians).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SavedCameraPose {
    pub yaw_mrad: i32,
    pub pitch_mrad: i32,
    pub dist_milli: i32,
    pub target_milli: [i32; 3],
}

impl SavedCameraPose {
    pub fn from_f32(yaw: f32, pitch: f32, distance: f32, target: [f32; 3]) -> Self {
        Self {
            yaw_mrad: (yaw * 1000.0).round() as i32,
            pitch_mrad: (pitch * 1000.0).round() as i32,
            dist_milli: (distance * 1000.0).round() as i32,
            target_milli: [
                (target[0] * 1000.0).round() as i32,
                (target[1] * 1000.0).round() as i32,
                (target[2] * 1000.0).round() as i32,
            ],
        }
    }

    pub fn yaw(&self) -> f32 {
        self.yaw_mrad as f32 / 1000.0
    }

    pub fn pitch(&self) -> f32 {
        self.pitch_mrad as f32 / 1000.0
    }

    pub fn distance(&self) -> f32 {
        self.dist_milli as f32 / 1000.0
    }

    pub fn target(&self) -> [f32; 3] {
        [
            self.target_milli[0] as f32 / 1000.0,
            self.target_milli[1] as f32 / 1000.0,
            self.target_milli[2] as f32 / 1000.0,
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShiftEntry {
    pub delta: Int3D,
    pub pieces: Vec<u8>,
    pub camera: Option<SavedCameraPose>,
}

/// Official disassembly level summary for a `PuzzleSolution`.
///
/// The primary level is the number of moves until the puzzle FIRST separates into two parts
/// (whether a single piece exits OR a multi-piece sub-assembly splits off).
/// When `first_split_pieces > 1`, `format_label()` formats `L<level>.<pieces>` (e.g. `L8.3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct DisassemblyLevel {
    /// Moves until the puzzle first comes apart (official burr level).
    pub first_separation: usize,
    /// Number of pieces separating together on that first separation move (`1` = single piece).
    pub first_split_pieces: usize,
    /// Total number of moves in the disassembly sequence (`shifts.len().saturating_sub(1)`).
    pub total_moves: usize,
}

impl DisassemblyLevel {
    /// Format as `L8` when a single piece exits first, or `L8.3` when 3 pieces split off first.
    pub fn format_label(self) -> String {
        if self.first_split_pieces > 1 {
            format!("L{}.{}", self.first_separation, self.first_split_pieces)
        } else {
            format!("L{}", self.first_separation)
        }
    }
}

/// Returns `true` if `sh` is a separation/exit move (either a single piece exiting to
/// `±OUT_OF_PUZ_POS` or a multi-piece sub-assembly splitting away by `>= 2 * axis_dim`).
#[inline]
pub fn is_separation_shift(sh: &ShiftEntry, grid_max: Int3D) -> bool {
    let d = sh.delta;
    if sh.pieces.len() == 1 {
        let t = grid_max.x.max(grid_max.y).max(grid_max.z).max(20);
        d.x.abs() >= t || d.y.abs() >= t || d.z.abs() >= t
    } else if sh.pieces.len() > 1 {
        let tx = grid_max.x.max(2) * 2;
        let ty = grid_max.y.max(2) * 2;
        let tz = grid_max.z.max(2) * 2;
        (d.x != 0 && d.x.abs() >= tx)
            || (d.y != 0 && d.y.abs() >= ty)
            || (d.z != 0 && d.z.abs() >= tz)
    } else {
        false
    }
}

/// Compute the official `DisassemblyLevel` from a solution's shift list and grid dimensions.
pub fn disassembly_level_of_shifts(shifts: &[ShiftEntry], grid_max: Int3D) -> DisassemblyLevel {
    let total_moves = shifts.len().saturating_sub(1);
    let mut step = 0usize;
    for sh in shifts.iter().skip(1) {
        step += 1;
        if is_separation_shift(sh, grid_max) {
            return DisassemblyLevel {
                first_separation: step,
                first_split_pieces: sh.pieces.len(),
                total_moves,
            };
        }
    }
    DisassemblyLevel {
        first_separation: step,
        first_split_pieces: usize::from(step > 0),
        total_moves,
    }
}

/// Compute the official `DisassemblyLevel` of a `PuzzleSolution`.
#[inline]
pub fn disassembly_level(sol: &PuzzleSolution) -> DisassemblyLevel {
    disassembly_level_of_shifts(&sol.shifts, sol.grid.max)
}

/// Compute per-stage move counts (BurrTools style, e.g. `[8, 3, 1, 1, 1]`) for tooltips/inspection.
pub fn disassembly_stage_levels(shifts: &[ShiftEntry], grid_max: Int3D) -> Vec<usize> {
    let mut stages = Vec::new();
    let mut cur = 0usize;
    for sh in shifts.iter().skip(1) {
        cur += 1;
        if is_separation_shift(sh, grid_max) {
            stages.push(cur);
            cur = 0;
        }
    }
    if cur > 0 {
        stages.push(cur);
    }
    stages
}

/// Summary of full-solver uniqueness verification for a generated or refined assembly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UniquenessReport {
    /// Disassembly level (first-piece shift count) of the target assembly itself.
    pub target_level: usize,
    /// Total distinct disassemblable assemblies found by the unrestricted solver.
    pub disassemblable_count: usize,
    /// Distinct disassemblable assemblies with a lower level than `target_level`.
    pub easier_count: usize,
    /// Lowest first-piece shift level found across all disassemblable assemblies.
    pub min_level: Option<usize>,
    /// True if the unrestricted solver finished exhaustively without hitting step/early-stop caps.
    pub exhaustive: bool,
    /// True iff `exhaustive` and there is exactly 1 disassemblable assembly (at `>= target_level`).
    pub is_unique_assembly: bool,
    /// True iff `exhaustive` and no disassemblable assembly has level `< target_level`.
    pub has_no_easier_solution: bool,
}

/// Saved camera tween clip stored inside `.puz` `MOVIE` directive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedCameraClip {
    pub start_ms: u32,
    pub end_ms: u32,
    /// Easing enum id: 0=Linear, 1=EaseIn, 2=EaseOut, 3=EaseInOut, 4=Step.
    pub ease: u8,
    pub start_pose: SavedCameraPose,
    pub end_pose: SavedCameraPose,
}

/// Saved disassembly tween clip stored inside `.puz` `MOVIE` directive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedStepClip {
    pub start_ms: u32,
    pub end_ms: u32,
    /// Easing enum id: 0=Linear, 1=EaseIn, 2=EaseOut, 3=EaseInOut, 4=Step.
    pub ease: u8,
    pub from_step_milli: i32,
    pub to_step_milli: i32,
}

/// Saved viewport settings keyframe stored inside `.puz` `MOVIE` directive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedViewportKey {
    pub time_ms: u32,
    pub ease: u8,
    pub exploded_milli: u16,
    pub opacity_milli: u16,
    pub open_milli: u16,
    pub edges_milli: u16,
    pub wood_tint_milli: u16,
    pub texture_milli: u16,
    pub shadow_milli: u16,
    pub checkered_milli: u16,
    pub chamfer_milli: u16,
    pub show_inside_milli: u16,
    pub solid_pieces: bool,
    /// `0` = SolidColors, `1` = WoodPerPiece, `2 + idx` = Wood(idx).
    pub material_tag: u8,
}

/// Saved visibility / pieces-grid keyframe stored inside `.puz` `MOVIE` directive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedVisibilityKey {
    pub time_ms: u32,
    pub fade_ms: u32,
    /// Bit `i` (0..32) indicates whether piece `i` is visible.
    pub piece_visible_mask: u32,
    pub show_result_overlay: bool,
    pub show_cage: bool,
    pub show_pieces_grid: bool,
}

/// Saved text/info overlay clip stored inside `.puz` `MOVIE` directive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedOverlayClip {
    pub start_ms: u32,
    pub end_ms: u32,
    pub fade_in_ms: u32,
    pub fade_out_ms: u32,
    pub position: u8,
    pub font_family: u8,
    pub font_size_milli: u32,
    pub text_color: [u8; 4],
    pub bg_color: [u8; 4],
    pub show_backdrop: bool,
    pub title: String,
    pub subtitle: String,
    pub body: String,
}

/// Saved movie timeline attached to a `PuzzleSolution` (serialized via `MOVIE`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SavedMovieData {
    pub duration_ms: u32,
    pub looping: bool,
    pub speed_pct: u32,
    pub camera_clips: Vec<SavedCameraClip>,
    pub step_clips: Vec<SavedStepClip>,
    pub viewport_keys: Vec<SavedViewportKey>,
    pub visibility_keys: Vec<SavedVisibilityKey>,
    pub overlay_clips: Vec<SavedOverlayClip>,
    pub step_badge_enabled: bool,
    pub step_badge_pos: u8,
    pub step_badge_font: u8,
    pub step_badge_size_milli: u32,
    pub step_badge_text_color: [u8; 4],
    pub step_badge_bg_color: [u8; 4],
    pub step_badge_show_backdrop: bool,
    pub show_aspect_guide: bool,
    pub custom_bg: Option<[u8; 3]>,
    /// Independent snapshot of the solution used by this movie timeline (serialized as `MOVIESOLUTION`).
    pub source_solution: Option<Box<PuzzleSolution>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PuzzleSolution {
    pub grid: VoxelGrid,
    /// Placement per 0-based piece index (`rotation == 255` or empty indicates unavailable metadata).
    pub placements: Vec<PiecePlacement>,
    /// Relative shift steps starting with `(0,0,0, [])`.
    pub shifts: Vec<ShiftEntry>,
    /// Cumulative piece positions derived from `shifts` (`positions[step][piece_idx]`).
    pub positions: Vec<[Int3D; MAX_PIECES]>,
    /// Optional uniqueness verification summary (serialized to `.puz` via `UNIQUENESS`).
    pub uniqueness: Option<UniquenessReport>,
    /// Optional saved movie editor timeline (serialized to `.puz` via `MOVIE`).
    pub movie: Option<SavedMovieData>,
    /// Optional BurrTools `<separationInfo>` level summary when no step-by-step moves exist.
    pub separation_info: Option<String>,
}

impl PuzzleSolution {
    pub fn new(grid: VoxelGrid, placements: Vec<PiecePlacement>, shifts: Vec<ShiftEntry>) -> Self {
        let mut sol = Self {
            grid,
            placements,
            shifts,
            positions: Vec::new(),
            uniqueness: None,
            movie: None,
            separation_info: None,
        };
        sol.make_positions_from_shifts();
        sol
    }

    pub fn has_placement_metadata(&self) -> bool {
        !self.placements.is_empty() && self.placements[0].rotation != 255
    }

    pub fn make_positions_from_shifts(&mut self) {
        self.positions.clear();
        if self.shifts.is_empty() {
            return;
        }
        self.positions.reserve(self.shifts.len());
        self.positions.push([Int3D::ZERO; MAX_PIECES]);
        for t in 1..self.shifts.len() {
            let mut cur = self.positions[t - 1];
            let sh = &self.shifts[t];
            for &piece_nr in &sh.pieces {
                if piece_nr >= 1 && (piece_nr as usize) <= MAX_PIECES {
                    let idx = (piece_nr - 1) as usize;
                    cur[idx] = cur[idx].add(sh.delta);
                }
            }
            self.positions.push(cur);
        }
    }

    /// Shift-level summary string matching `TPuzzleSolution.GetOplInfoStr`.
    pub fn shift_level_string(&self) -> String {
        let mut out = String::new();
        let mut last = 0usize;
        for (i, sh) in self.shifts.iter().enumerate().skip(1) {
            if sh.delta.x.abs() > 32 || sh.delta.y.abs() > 32 || sh.delta.z.abs() > 32 {
                if !out.is_empty() {
                    out.push('-');
                }
                out.push_str(&(i - last).to_string());
                last = i;
            }
        }
        out
    }
}

/// Checks whether two solved grids are identical up to a bijection of piece indices (`1..=MAX_PIECES`).
pub fn same_object_up_to_relabeling(a: &VoxelGrid, b: &VoxelGrid) -> bool {
    if a.max != b.max || a.data.len() != b.data.len() {
        return false;
    }
    let mut fwd = [0u8; MAX_PIECES + 1];
    let mut rev = [0u8; MAX_PIECES + 1];

    for (&va, &vb) in a.data.iter().zip(b.data.iter()) {
        if va > 0 && (va as usize) <= MAX_PIECES {
            if vb == 0 || (vb as usize) > MAX_PIECES {
                return false;
            }
            let fa = fwd[va as usize];
            let rb = rev[vb as usize];
            if fa == 0 && rb == 0 {
                fwd[va as usize] = vb;
                rev[vb as usize] = va;
            } else if fa != vb || rb != va {
                return false;
            }
        } else if vb > 0 && (vb as usize) <= MAX_PIECES {
            return false;
        }
    }
    true
}

/// Checks whether `candidate` matches any existing solution under any of the 48 octahedral
/// symmetries (24 proper rotations × optional Y-axis mirror), up to piece relabeling.
pub fn is_duplicate_solution(existing: &[PuzzleSolution], candidate: &VoxelGrid) -> bool {
    if existing.is_empty() {
        return false;
    }
    for rot in 0..24u8 {
        let rotated = candidate.rotated(rot);
        if rotated.max != candidate.max {
            continue;
        }
        if existing
            .iter()
            .any(|sol| same_object_up_to_relabeling(&sol.grid, &rotated))
        {
            return true;
        }
        let mirrored = rotated.mirrored(1);
        if existing
            .iter()
            .any(|sol| same_object_up_to_relabeling(&sol.grid, &mirrored))
        {
            return true;
        }
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SolveOptions {
    pub disassemble: bool,
    pub allow_doubles: bool,
    pub save_solutions: bool,
    pub scan_for_placement: bool,
}

impl Default for SolveOptions {
    fn default() -> Self {
        Self {
            disassemble: true,
            allow_doubles: false,
            save_solutions: true,
            scan_for_placement: false,
        }
    }
}

/// Summary of why assemblies failed to disassemble during a solve run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DisassemblyDiagnostics {
    /// Assemblies where no piece/subset could slide even 1 voxel in any direction.
    pub immediately_locked: u64,
    /// Assemblies where pieces could slide internally, but 0 pieces separated.
    pub locked_with_zero_removed: u64,
    /// Assemblies where 1+ pieces separated before the remaining sub-assembly locked.
    pub partially_locked: u64,
    /// Maximum number of pieces separated before locking across failed assemblies.
    pub best_removed_count: u8,
    /// Bitmask of 0-based pieces that remained locked in that best partial attempt.
    pub best_locked_mask: u64,
    /// True if the immovable cage was still active when the best attempt locked.
    pub best_locked_with_cage: bool,
}

impl DisassemblyDiagnostics {
    pub fn merge(&mut self, other: Self) {
        self.immediately_locked += other.immediately_locked;
        self.locked_with_zero_removed += other.locked_with_zero_removed;
        self.partially_locked += other.partially_locked;
        if other.best_removed_count > self.best_removed_count
            || (other.best_removed_count == 0
                && self.best_removed_count == 0
                && self.best_locked_mask == 0
                && other.best_locked_mask != 0)
        {
            self.best_removed_count = other.best_removed_count;
            self.best_locked_mask = other.best_locked_mask;
            self.best_locked_with_cage = other.best_locked_with_cage;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PuzzleStats {
    pub solutions_disassembled: i64,
    pub solutions_assembled: i64,
    pub total_piece_checked: u64,
    pub total_piece_backtrack: u64,
    pub total_piece_fit: u64,
    pub progress: i32,
    pub recurse_progress: [usize; MAX_PIECES],
    pub recurse_count_to: [usize; MAX_PIECES],
    pub msecs_left: u64,
    pub msecs_elapsed: u64,
    pub total_piece_moved: u64,
    pub total_puzzle_move_check: u64,
    pub disasm_diag: DisassemblyDiagnostics,
}

impl Default for PuzzleStats {
    fn default() -> Self {
        Self {
            solutions_disassembled: 0,
            solutions_assembled: 0,
            total_piece_checked: 0,
            total_piece_backtrack: 0,
            total_piece_fit: 0,
            progress: 0,
            recurse_progress: [0; MAX_PIECES],
            recurse_count_to: [0; MAX_PIECES],
            msecs_left: 0,
            msecs_elapsed: 0,
            total_piece_moved: 0,
            total_puzzle_move_check: 0,
            disasm_diag: DisassemblyDiagnostics::default(),
        }
    }
}

/// An RGB constraint color (`1`-based index in `Puzzle::color_palette`; `0` = uncolored / neutral).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConstraintColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl ConstraintColor {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

#[derive(Debug, Clone)]
pub struct Puzzle {
    pub pieces: Vec<VoxelGrid>,
    /// Optional human-readable names per 0-based piece index (serialized as `PIECENAME` in `.puz`).
    pub piece_names: Vec<String>,
    /// Optional disassembly group IDs per 0-based piece index (`0` = independent; serialized as `PIECEGROUP` in `.puz`).
    pub piece_groups: Vec<u16>,
    /// Optional piece weights per 0-based piece index (`1` = default; heavier pieces stay stationary during disassembly).
    pub piece_weights: Vec<u32>,
    /// Optional constraint color palette (`1`-based indices in `result_colors` / `piece_colors`;
    /// `0` = uncolored / neutral). Empty when no color restrictions are defined.
    pub color_palette: Vec<ConstraintColor>,
    /// Allowed `(piece_color, result_color)` pairs (both 1-based into `color_palette`).
    /// Uncolored voxels (`0`) on either side are always allowed.
    pub color_rules: Vec<(u8, u8)>,
    /// Optional per-voxel 1-based constraint colors for `result` (aligned with `result.max`).
    pub result_colors: VoxelGrid,
    /// Optional per-voxel 1-based constraint colors per 0-based piece index (aligned with `pieces[i].max`).
    pub piece_colors: Vec<VoxelGrid>,
    pub result: VoxelGrid,
    pub edge: VoxelGrid,
    pub edge_edited: bool,
    /// Optional immovable cage occupying fixed voxels in the `result.max` frame.
    /// Movable pieces cannot occupy or pass through cage voxels during assembly or disassembly.
    pub cage: VoxelGrid,
    pub options: SolveOptions,
    pub piece_placements: [Option<Vec<PiecePlacement>>; MAX_PIECES],
    /// Optional fixed-dimension (`result.max`) placement envelopes restricting where pieces may be
    /// placed during solving and serving as templates for the future burr generator.
    pub placement_volumes: Vec<VoxelGrid>,
    pub engine_version: Option<i32>,
    pub solve_analyzed: bool,
    pub solve_started: bool,
    pub solve_finished: bool,
    pub stats: PuzzleStats,
    pub solutions: Vec<PuzzleSolution>,
    /// Generated candidate assemblies produced by the burr generator (saved to `.puz` as `GENERATED`).
    pub generated_solutions: Vec<PuzzleSolution>,
    /// Optional generator options saved to `.puz` as `GENOPTIONS`.
    pub generator_options: Option<crate::generator::GeneratorOptions>,
    /// Optional generator progress and discovery statistics saved to `.puz` as `GENSTATS`.
    pub generator_stats: Option<crate::generator::GeneratorStats>,
    /// Optional resumable generator checkpoint saved to `.puz` as `GENSTATE`.
    pub generator_state: Option<crate::generator::GeneratorCheckpoint>,
    /// Optional puzzle-level movie timeline (with its own saved solution) serialized as `MOVIE` + `MOVIESOLUTION`.
    pub movie: Option<SavedMovieData>,
    pub info: Vec<String>,
    pub info_popup: bool,
    pub solve_log: Vec<String>,
}

impl Default for Puzzle {
    fn default() -> Self {
        Self::new()
    }
}

impl Puzzle {
    pub fn new() -> Self {
        Self {
            pieces: Vec::new(),
            piece_names: Vec::new(),
            piece_groups: Vec::new(),
            piece_weights: Vec::new(),
            color_palette: Vec::new(),
            color_rules: Vec::new(),
            result_colors: VoxelGrid::default(),
            piece_colors: Vec::new(),
            result: VoxelGrid::default(),
            edge: VoxelGrid::default(),
            edge_edited: false,
            cage: VoxelGrid::default(),
            options: SolveOptions::default(),
            piece_placements: std::array::from_fn(|_| None),
            placement_volumes: Vec::new(),
            engine_version: None,
            solve_analyzed: false,
            solve_started: false,
            solve_finished: false,
            stats: PuzzleStats::default(),
            solutions: Vec::new(),
            generated_solutions: Vec::new(),
            generator_options: None,
            generator_stats: None,
            generator_state: None,
            movie: None,
            info: Vec::new(),
            info_popup: false,
            solve_log: Vec::new(),
        }
    }

    pub fn piece_name(&self, idx: usize) -> &str {
        self.piece_names
            .get(idx)
            .map(String::as_str)
            .unwrap_or("")
    }

    pub fn set_piece_name(&mut self, idx: usize, name: String) {
        if self.piece_names.len() <= idx {
            self.piece_names.resize(idx + 1, String::new());
        }
        self.piece_names[idx] = name;
    }

    pub fn piece_display_label(&self, idx: usize) -> String {
        let name = self.piece_name(idx).trim();
        if name.is_empty() {
            format!("#{}", idx + 1)
        } else {
            format!("#{} {name}", idx + 1)
        }
    }

    pub fn piece_group(&self, idx: usize) -> u16 {
        self.piece_groups.get(idx).copied().unwrap_or(0)
    }

    pub fn set_piece_group(&mut self, idx: usize, group: u16) {
        if self.piece_groups.len() <= idx {
            self.piece_groups.resize(idx + 1, 0);
        }
        self.piece_groups[idx] = group;
    }

    pub fn piece_weight(&self, idx: usize) -> u32 {
        self.piece_weights
            .get(idx)
            .copied()
            .filter(|&w| w > 0)
            .unwrap_or(1)
    }

    pub fn set_piece_weight(&mut self, idx: usize, weight: u32) {
        if self.piece_weights.len() <= idx {
            self.piece_weights.resize(idx + 1, 1);
        }
        self.piece_weights[idx] = weight.max(1);
    }

    pub fn sync_piece_metadata(&mut self) {
        let len = self.pieces.len();
        self.piece_names.truncate(len);
        self.piece_groups.truncate(len);
        self.piece_weights.truncate(len);
        self.piece_colors.truncate(len);
    }

    /// Returns `true` when this puzzle defines at least one constraint color in its palette.
    pub fn has_color_constraints(&self) -> bool {
        !self.color_palette.is_empty()
    }

    /// Returns `true` when a piece voxel of color `piece_color` may occupy a result voxel of
    /// color `result_color`. Color `0` (uncolored / neutral) on either side is always allowed.
    pub fn color_allowed(&self, piece_color: u8, result_color: u8) -> bool {
        piece_color == 0
            || result_color == 0
            || self.color_rules.contains(&(piece_color, result_color))
    }

    /// Enable or disable a 1-based `(piece_color, result_color)` compatibility rule.
    pub fn set_color_rule(&mut self, piece_color: u8, result_color: u8, allowed: bool) {
        if piece_color == 0 || result_color == 0 {
            return;
        }
        let pair = (piece_color, result_color);
        if allowed {
            if !self.color_rules.contains(&pair) {
                self.color_rules.push(pair);
                self.color_rules.sort_unstable();
            }
        } else {
            self.color_rules.retain(|&p| p != pair);
        }
    }

    /// Append a new constraint color to the palette (up to 64 colors), enabling same-color
    /// matching `(idx, idx)` by default. Returns the 1-based color index, or `0` if full.
    pub fn add_constraint_color(&mut self, color: ConstraintColor) -> u8 {
        if self.color_palette.len() >= 64 {
            return 0;
        }
        self.color_palette.push(color);
        let idx = self.color_palette.len() as u8;
        self.set_color_rule(idx, idx, true);
        idx
    }

    /// Remove a 1-based constraint color from the palette, clearing voxels of that color and
    /// shifting higher color indices down by 1 across `result_colors`, `piece_colors`, and `color_rules`.
    pub fn remove_constraint_color(&mut self, color_idx: u8) {
        if color_idx == 0 || (color_idx as usize) > self.color_palette.len() {
            return;
        }
        self.color_palette.remove((color_idx - 1) as usize);
        let remap_grid = |g: &mut VoxelGrid| {
            for v in &mut g.data {
                if *v == color_idx {
                    *v = 0;
                } else if *v > color_idx {
                    *v -= 1;
                }
            }
        };
        remap_grid(&mut self.result_colors);
        for pc in &mut self.piece_colors {
            remap_grid(pc);
        }
        let mut next_rules = Vec::with_capacity(self.color_rules.len());
        for &(p, r) in &self.color_rules {
            if p == color_idx || r == color_idx {
                continue;
            }
            let np = if p > color_idx { p - 1 } else { p };
            let nr = if r > color_idx { r - 1 } else { r };
            if !next_rules.contains(&(np, nr)) {
                next_rules.push((np, nr));
            }
        }
        next_rules.sort_unstable();
        self.color_rules = next_rules;
        if self.color_palette.is_empty() {
            self.clear_color_constraints();
        }
    }

    /// Remove all constraint colors, rules, and per-voxel color grids.
    pub fn clear_color_constraints(&mut self) {
        self.color_palette.clear();
        self.color_rules.clear();
        self.result_colors = VoxelGrid::default();
        self.piece_colors.clear();
    }

    /// Returns `self.result_colors` aligned to `target_max` (masked by effective non-cage result
    /// occupancy and valid palette range), or `None` if no colored result voxels exist.
    pub fn aligned_result_colors(&self, target_max: Int3D) -> Option<VoxelGrid> {
        let max_c = self.color_palette.len() as u8;
        if max_c == 0
            || self.result_colors.max.x <= 0
            || self.result_colors.max.y <= 0
            || self.result_colors.max.z <= 0
            || target_max.x <= 0
            || target_max.y <= 0
            || target_max.z <= 0
        {
            return None;
        }
        let mut g = if self.result_colors.max == target_max {
            self.result_colors.clone()
        } else {
            self.result_colors.resized(target_max)
        };
        let eff_res = self.effective_result_without_cage();
        let eff_aligned = if eff_res.max == target_max {
            eff_res
        } else {
            eff_res.resized(target_max)
        };
        let mut any = false;
        for (c, &r) in g.data.iter_mut().zip(eff_aligned.data.iter()) {
            if r == 0 || *c > max_c {
                *c = 0;
            } else if *c != 0 {
                any = true;
            }
        }
        any.then_some(g)
    }

    /// Returns `self.piece_colors[idx]` aligned to `self.pieces[idx].max` (masked by piece
    /// occupancy and valid palette range), or `None` if no colored voxels exist on this piece.
    pub fn aligned_piece_colors(&self, idx: usize) -> Option<VoxelGrid> {
        let max_c = self.color_palette.len() as u8;
        let piece = self.pieces.get(idx)?;
        let raw = self.piece_colors.get(idx)?;
        if max_c == 0 || raw.max.x <= 0 || raw.max.y <= 0 || raw.max.z <= 0 {
            return None;
        }
        let mut g = if raw.max == piece.max {
            raw.clone()
        } else {
            raw.resized(piece.max)
        };
        let mut any = false;
        for (c, &p) in g.data.iter_mut().zip(piece.data.iter()) {
            if p == 0 || *c > max_c {
                *c = 0;
            } else if *c != 0 {
                any = true;
            }
        }
        any.then_some(g)
    }

    /// Ensures `self.result_colors` matches `self.result.max` and returns a mutable reference.
    pub fn ensure_result_colors_mut(&mut self) -> &mut VoxelGrid {
        let target = self.result.max;
        if self.result_colors.max != target {
            self.result_colors = self.result_colors.resized(target);
        }
        &mut self.result_colors
    }

    /// Ensures `self.piece_colors[idx]` exists and matches `self.pieces[idx].max`.
    pub fn ensure_piece_colors_mut(&mut self, idx: usize) -> &mut VoxelGrid {
        if self.piece_colors.len() <= idx {
            self.piece_colors.resize(idx + 1, VoxelGrid::default());
        }
        let target = self.pieces.get(idx).map(|p| p.max).unwrap_or(Int3D::ZERO);
        if self.piece_colors[idx].max != target {
            self.piece_colors[idx] = self.piece_colors[idx].resized(target);
        }
        &mut self.piece_colors[idx]
    }

    /// Project `self.result_colors` onto every piece's `piece_colors` using the piece placements
    /// of `self.solutions[sol_idx]`, so that solution satisfies the puzzle's color constraints.
    /// Returns the number of pieces updated.
    pub fn apply_result_colors_from_solution(&mut self, sol_idx: usize) -> usize {
        if !self.has_color_constraints() {
            return 0;
        }
        let Some(sol) = self.solutions.get(sol_idx).cloned() else {
            return 0;
        };
        let aligned_rc = if self.result_colors.max == sol.grid.max {
            self.result_colors.clone()
        } else {
            self.result_colors.resized(sol.grid.max)
        };
        let max_c = self.color_palette.len() as u8;

        // Ensure same-color rules exist if the user hasn't configured any rules yet.
        if self.color_rules.is_empty() {
            for c in 1..=max_c {
                self.set_color_rule(c, c, true);
            }
        }

        let piece_count = self.pieces.len();
        if self.piece_colors.len() < piece_count {
            self.piece_colors.resize(piece_count, VoxelGrid::default());
        }

        let has_meta = sol.has_placement_metadata();
        let mut updated = 0usize;

        for p_idx in 0..piece_count {
            let piece = &self.pieces[p_idx];
            if piece.max.x <= 0 || piece.max.y <= 0 || piece.max.z <= 0 {
                continue;
            }
            let placement = if has_meta {
                sol.placements
                    .get(p_idx)
                    .filter(|pl| pl.rotation != 255)
                    .map(|pl| (xyz_from_offset(sol.grid.max, pl.offset as usize), pl.rotation))
            } else {
                recover_piece_placement_in_grid(piece, &sol.grid, (p_idx + 1) as u8)
            };

            let Some((origin, rot)) = placement else {
                continue;
            };

            let mut pc = VoxelGrid::new(piece.max);
            for lz in 0..piece.max.z {
                for ly in 0..piece.max.y {
                    for lx in 0..piece.max.x {
                        if piece.get(lx, ly, lz) != 0 {
                            let (rp, _) = do_rot(rot, Int3D::new(lx, ly, lz), piece.max);
                            let wx = origin.x + rp.x;
                            let wy = origin.y + rp.y;
                            let wz = origin.z + rp.z;
                            let rc = aligned_rc.get(wx, wy, wz);
                            if rc > 0 && rc <= max_c {
                                pc.set(lx, ly, lz, rc);
                            }
                        }
                    }
                }
            }
            self.piece_colors[p_idx] = pc;
            updated += 1;
        }
        updated
    }

    pub fn ensure_edge_grid(&mut self) {
        if !self.edge_edited {
            self.edge = self.effective_result_without_cage().default_edge_grid(false);
        }
    }

    /// Mark `Must contain` (`edge`) as explicitly empty so no voxels are required to be filled.
    pub fn clear_must_contain(&mut self) {
        let target = if self.result.max.x > 0 && self.result.max.y > 0 && self.result.max.z > 0 {
            self.result.max
        } else {
            self.edge.max
        };
        self.edge = VoxelGrid::new(target);
        self.edge_edited = true;
    }

    /// Returns `true` when this puzzle defines at least one immovable cage voxel.
    pub fn has_cage(&self) -> bool {
        self.cage.max.x > 0
            && self.cage.max.y > 0
            && self.cage.max.z > 0
            && self.cage.count_nonzero() > 0
    }

    /// Returns `self.cage` aligned to `target_max`, or `None` if no cage voxels lie inside it.
    pub fn aligned_cage(&self, target_max: Int3D) -> Option<VoxelGrid> {
        if !self.has_cage() || target_max.x <= 0 || target_max.y <= 0 || target_max.z <= 0 {
            return None;
        }
        let g = if self.cage.max == target_max {
            self.cage.clone()
        } else {
            self.cage.resized(target_max)
        };
        if g.count_nonzero() > 0 {
            Some(g)
        } else {
            None
        }
    }

    /// Returns `self.result` with any overlapping `self.cage` voxels cleared.
    pub fn effective_result_without_cage(&self) -> VoxelGrid {
        let mut res = self.result.clone();
        if let Some(cage) = self.aligned_cage(res.max) {
            for (r, &c) in res.data.iter_mut().zip(cage.data.iter()) {
                if c != 0 {
                    *r = 0;
                }
            }
        }
        res
    }

    /// Keep `edge`, `cage`, and all placement volume grids aligned with `self.result.max`.
    pub fn sync_placement_dims(&mut self) {
        let target = self.result.max;
        if target.x <= 0 || target.y <= 0 || target.z <= 0 {
            return;
        }
        if self.edge.max != target && (self.edge_edited || self.edge.max.x > 0) {
            self.edge = self.edge.resized(target);
        }
        if self.cage.max != target && self.cage.max.x > 0 {
            self.cage = self.cage.resized(target);
        }
        if self.result_colors.max != target && self.result_colors.max.x > 0 {
            self.result_colors = self.result_colors.resized(target);
        }
        for pv in &mut self.placement_volumes {
            if pv.max != target {
                *pv = pv.resized(target);
            }
        }
    }

    /// Generate one placement volume per piece present in `self.solutions[sol_idx]`.
    /// When `fill_bounds` is `true`, each volume is filled to the piece's axis-aligned bounding
    /// box (clipped to `self.result` when non-empty); otherwise exact occupied voxels are copied.
    pub fn generate_placements_from_solution(
        &self,
        sol_idx: usize,
        fill_bounds: bool,
    ) -> Vec<VoxelGrid> {
        let Some(sol) = self.solutions.get(sol_idx) else {
            return Vec::new();
        };
        self.generate_placements_from_grid(&sol.grid, fill_bounds)
    }

    /// Generate one placement volume per piece present in `sol_grid`.
    /// When `fill_bounds` is `true`, each volume is filled to the piece's axis-aligned bounding
    /// box (clipped to `self.result` when non-empty); otherwise exact occupied voxels are copied.
    pub fn generate_placements_from_grid(
        &self,
        sol_grid: &VoxelGrid,
        fill_bounds: bool,
    ) -> Vec<VoxelGrid> {
        let target = if self.result.max.x > 0 && self.result.max.y > 0 && self.result.max.z > 0 {
            self.result.max
        } else {
            sol_grid.max
        };
        if target.x <= 0 || target.y <= 0 || target.z <= 0 {
            return Vec::new();
        }
        let clip_to_result = self.result.max == target && self.result.count_nonzero() > 0;
        let cage = self.aligned_cage(target);

        let mut max_pid = 0u8;
        for &v in &sol_grid.data {
            if v > max_pid && (v as usize) <= MAX_PIECES {
                max_pid = v;
            }
        }

        let mut out = Vec::new();
        for pid in 1..=max_pid {
            let mut min_p = Int3D::new(i16::MAX, i16::MAX, i16::MAX);
            let mut max_p = Int3D::new(i16::MIN, i16::MIN, i16::MIN);
            let mut any = false;
            let mut g = VoxelGrid::new(target);

            let mx = sol_grid.max.x.min(target.x);
            let my = sol_grid.max.y.min(target.y);
            let mz = sol_grid.max.z.min(target.z);
            for z in 0..mz {
                for y in 0..my {
                    for x in 0..mx {
                        if sol_grid.get(x, y, z) == pid {
                            let blocked_by_cage = cage
                                .as_ref()
                                .is_some_and(|cg| cg.get(x, y, z) != 0);
                            if blocked_by_cage {
                                continue;
                            }
                            any = true;
                            min_p.x = min_p.x.min(x);
                            min_p.y = min_p.y.min(y);
                            min_p.z = min_p.z.min(z);
                            max_p.x = max_p.x.max(x);
                            max_p.y = max_p.y.max(y);
                            max_p.z = max_p.z.max(z);
                            if !fill_bounds {
                                g.set(x, y, z, (out.len() + 1) as u8);
                            }
                        }
                    }
                }
            }
            if !any {
                continue;
            }
            if fill_bounds {
                let slot_color = (out.len() + 1) as u8;
                for z in min_p.z..=max_p.z {
                    for y in min_p.y..=max_p.y {
                        for x in min_p.x..=max_p.x {
                            let blocked_by_cage = cage
                                .as_ref()
                                .is_some_and(|cg| cg.get(x, y, z) != 0);
                            if !blocked_by_cage && (!clip_to_result || self.result.get(x, y, z) != 0)
                            {
                                g.set(x, y, z, slot_color);
                            }
                        }
                    }
                }
            }
            out.push(g);
        }
        out
    }
}

/// Recover `(origin, rot)` such that placing `piece.rotated(rot)` at `origin` matches all voxels
/// labeled `piece_id` in `sol_grid`. Used when `PuzzleSolution` lacks explicit `PiecePlacement` metadata.
fn recover_piece_placement_in_grid(
    piece: &VoxelGrid,
    sol_grid: &VoxelGrid,
    piece_id: u8,
) -> Option<(Int3D, u8)> {
    let mut min_s = Int3D::new(i16::MAX, i16::MAX, i16::MAX);
    let mut count_s = 0usize;
    for z in 0..sol_grid.max.z {
        for y in 0..sol_grid.max.y {
            for x in 0..sol_grid.max.x {
                if sol_grid.get(x, y, z) == piece_id {
                    min_s.x = min_s.x.min(x);
                    min_s.y = min_s.y.min(y);
                    min_s.z = min_s.z.min(z);
                    count_s += 1;
                }
            }
        }
    }
    if count_s == 0 || piece.count_nonzero() != count_s {
        return None;
    }

    for rot in 0..24u8 {
        let r = if rot == 0 {
            piece.clone()
        } else {
            piece.rotated(rot)
        };
        let mut min_r = Int3D::new(i16::MAX, i16::MAX, i16::MAX);
        for z in 0..r.max.z {
            for y in 0..r.max.y {
                for x in 0..r.max.x {
                    if r.get(x, y, z) != 0 {
                        min_r.x = min_r.x.min(x);
                        min_r.y = min_r.y.min(y);
                        min_r.z = min_r.z.min(z);
                    }
                }
            }
        }
        let origin = Int3D::new(min_s.x - min_r.x, min_s.y - min_r.y, min_s.z - min_r.z);
        let mut ok = true;
        'check: for z in 0..r.max.z {
            for y in 0..r.max.y {
                for x in 0..r.max.x {
                    if r.get(x, y, z) != 0 {
                        let wx = origin.x + x;
                        let wy = origin.y + y;
                        let wz = origin.z + z;
                        if sol_grid.get(wx, wy, wz) != piece_id {
                            ok = false;
                            break 'check;
                        }
                    }
                }
            }
        }
        if ok {
            return Some((origin, rot));
        }
    }
    None
}

/// Returns the number of unique proper rotation matrices produced by `do_rot(0..24)`.
pub fn count_unique_rotations() -> usize {
    let mut seen = HashSet::new();
    let probe = Int3D::new(10, 20, 30);
    for r in 0..24u8 {
        let (o, _) = do_rot(r, Int3D::ZERO, probe);
        let (ex, _) = do_rot(r, Int3D::new(1, 0, 0), probe);
        let (ey, _) = do_rot(r, Int3D::new(0, 1, 0), probe);
        let (ez, _) = do_rot(r, Int3D::new(0, 0, 1), probe);
        let m = (
            (ex.x - o.x, ex.y - o.y, ex.z - o.z),
            (ey.x - o.x, ey.y - o.y, ey.z - o.z),
            (ez.x - o.x, ez.y - o.y, ez.z - o.z),
        );
        seen.insert(m);
    }
    seen.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn do_rot_has_24_unique_proper_rotations() {
        assert_eq!(count_unique_rotations(), 24);
        let probe = Int3D::new(10, 20, 30);
        for r in 0..24u8 {
            let (o, _) = do_rot(r, Int3D::ZERO, probe);
            let (ex, _) = do_rot(r, Int3D::new(1, 0, 0), probe);
            let (ey, _) = do_rot(r, Int3D::new(0, 1, 0), probe);
            let (ez, _) = do_rot(r, Int3D::new(0, 0, 1), probe);
            let c0 = [ex.x - o.x, ex.y - o.y, ex.z - o.z];
            let c1 = [ey.x - o.x, ey.y - o.y, ey.z - o.z];
            let c2 = [ez.x - o.x, ez.y - o.y, ez.z - o.z];
            let det = (c0[0] as i32) * ((c1[1] * c2[2] - c1[2] * c2[1]) as i32)
                - (c1[0] as i32) * ((c0[1] * c2[2] - c0[2] * c2[1]) as i32)
                + (c2[0] as i32) * ((c0[1] * c1[2] - c0[2] * c1[1]) as i32);
            assert_eq!(det, 1, "rotation {r} must have det=+1, got {det}");
        }
    }

    #[test]
    fn do_rot_matches_spec_samples() {
        let m = Int3D::new(3, 5, 7);
        assert_eq!(do_rot(0, Int3D::new(1, 2, 3), m), (Int3D::new(1, 2, 3), Int3D::new(3, 5, 7)));
        assert_eq!(do_rot(1, Int3D::new(1, 2, 3), m), (Int3D::new(2, 1, 3), Int3D::new(5, 3, 7)));
        assert_eq!(do_rot(4, Int3D::new(1, 2, 3), m), (Int3D::new(1, 3, 2), Int3D::new(3, 7, 5)));
        assert_eq!(do_rot(16, Int3D::new(1, 2, 3), m), (Int3D::new(3, 2, 1), Int3D::new(7, 5, 3)));
        assert_eq!(do_rot(20, Int3D::new(1, 2, 3), m), (Int3D::new(3, 2, 1), Int3D::new(7, 5, 3)));
        assert_eq!(do_rot(23, Int3D::new(1, 2, 3), m), (Int3D::new(3, 1, 2), Int3D::new(7, 3, 5)));
    }

    #[test]
    fn trim_and_fragments() {
        let mut g = VoxelGrid::new(Int3D::new(5, 5, 5));
        g.set(1, 2, 3, 1);
        g.set(2, 2, 3, 1);
        g.set(4, 4, 4, 1);
        assert_eq!(g.count_fragments(), 2);
        assert!(g.trim());
        assert_eq!(g.max, Int3D::new(4, 3, 2));
        assert_eq!(g.get(0, 0, 0), 1);
        assert_eq!(g.get(1, 0, 0), 1);
        assert_eq!(g.get(3, 2, 1), 1);
    }

    #[test]
    fn offset_roundtrip() {
        let m = Int3D::new(7, 5, 9);
        for z in 0..m.z {
            for y in 0..m.y {
                for x in 0..m.x {
                    let p = Int3D::new(x, y, z);
                    assert_eq!(xyz_from_offset(m, offset_for_max(m, p)), p);
                }
            }
        }
    }

    #[test]
    fn official_disassembly_level_formats_single_and_multi_piece_splits() {
        let max = Int3D::new(6, 6, 6);
        let slide = |p: u8| ShiftEntry {
            delta: Int3D::new(1, 0, 0),
            pieces: vec![p],
            camera: None,
        };
        // 3 pieces split off together on move 8 (delta = -12 = -2*6), then single piece exits on move 11.
        let mut shifts = vec![ShiftEntry::default()];
        for _ in 0..7 {
            shifts.push(slide(1));
        }
        shifts.push(ShiftEntry {
            delta: Int3D::new(0, 0, -12),
            pieces: vec![2, 3, 5],
            camera: None,
        });
        shifts.push(slide(2));
        shifts.push(slide(3));
        shifts.push(ShiftEntry {
            delta: Int3D::new(OUT_OF_PUZ_POS, 0, 0),
            pieces: vec![2],
            camera: None,
        });
        let dl = disassembly_level_of_shifts(&shifts, max);
        assert_eq!(dl.first_separation, 8);
        assert_eq!(dl.first_split_pieces, 3);
        assert_eq!(dl.total_moves, 11);
        assert_eq!(dl.format_label(), "L8.3");
        assert_eq!(disassembly_stage_levels(&shifts, max), vec![8, 3]);

        // Single-piece exit on move 4 -> L4 (no dot suffix).
        let single_shifts = vec![
            ShiftEntry::default(),
            slide(1),
            slide(2),
            slide(1),
            ShiftEntry {
                delta: Int3D::new(0, -OUT_OF_PUZ_POS, 0),
                pieces: vec![1],
                camera: None,
            },
        ];
        let dl_single = disassembly_level_of_shifts(&single_shifts, max);
        assert_eq!(dl_single.first_separation, 4);
        assert_eq!(dl_single.first_split_pieces, 1);
        assert_eq!(dl_single.format_label(), "L4");
    }

    #[test]
    fn generate_placements_from_grid_exact_and_bounds() {
        let max = Int3D::new(3, 2, 1);
        let mut res = VoxelGrid::new(max);
        for y in 0..2 {
            for x in 0..3 {
                res.set(x, y, 0, 1);
            }
        }
        let mut sol_grid = VoxelGrid::new(max);
        // Piece 1: L-shape of 3 voxels inside a 2x2 bounding box (0..=1, 0..=1).
        sol_grid.set(0, 0, 0, 1);
        sol_grid.set(1, 0, 0, 1);
        sol_grid.set(0, 1, 0, 1);
        // Piece 2: 1 voxel at (2, 1, 0) plus one overlapping a cage voxel at (2, 0, 0).
        sol_grid.set(2, 1, 0, 2);
        sol_grid.set(2, 0, 0, 2);

        let mut cage = VoxelGrid::new(max);
        cage.set(2, 0, 0, 1);

        let mut puz = Puzzle::new();
        puz.result = res;
        puz.cage = cage;

        let exact = puz.generate_placements_from_grid(&sol_grid, false);
        assert_eq!(exact.len(), 2);
        assert_eq!(exact[0].count_nonzero(), 3);
        assert_eq!(exact[0].get(1, 1, 0), 0);
        assert_eq!(exact[1].count_nonzero(), 1);
        assert_eq!(exact[1].get(2, 0, 0), 0);

        let bounds = puz.generate_placements_from_grid(&sol_grid, true);
        assert_eq!(bounds.len(), 2);
        assert_eq!(bounds[0].count_nonzero(), 4);
        assert_eq!(bounds[0].get(1, 1, 0), 1);
        assert_eq!(bounds[1].count_nonzero(), 1);
        assert_eq!(bounds[1].get(2, 0, 0), 0);
    }
}
