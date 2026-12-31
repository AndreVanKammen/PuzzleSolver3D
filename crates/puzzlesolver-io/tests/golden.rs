use std::path::PathBuf;

use puzzlesolver_core::{analyze_puzzle, disassemble_solution, solve_puzzle};
use puzzlesolver_io::parse_puz_file;

fn test_data_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("test-data")
        .join(name)
}

fn local_test_data_path(name: &str) -> PathBuf {
    test_data_path("local").join(name)
}

fn verify_golden(file_name: &str) {
    let puzzle = parse_puz_file(test_data_path(file_name))
        .unwrap_or_else(|e| panic!("failed to parse {file_name}: {e}"));

    let expected_assembled = puzzle.stats.solutions_assembled;
    let expected_disassembled = puzzle.stats.solutions_disassembled;

    let report = solve_puzzle(&puzzle)
        .unwrap_or_else(|e| panic!("failed to solve {file_name}: {e}"));

    assert_eq!(
        report.stats.solutions_assembled, expected_assembled,
        "{file_name}: assembled (Fitting) count mismatch: got {}, expected {}",
        report.stats.solutions_assembled, expected_assembled
    );
    assert_eq!(
        report.stats.solutions_disassembled, expected_disassembled,
        "{file_name}: disassembled (Not locked) count mismatch: got {}, expected {}",
        report.stats.solutions_disassembled, expected_disassembled
    );
    assert_eq!(
        report.solutions.len() as i64,
        expected_disassembled,
        "{file_name}: saved solution count mismatch"
    );

    // Every saved solution in the file with valid placement metadata should be disassemblable.
    let analysis = analyze_puzzle(&puzzle).expect("analyze for disassembly check");
    for (i, sol) in puzzle.solutions.iter().enumerate() {
        if sol.has_placement_metadata() && puzzle.options.disassemble {
            let result = disassemble_solution(&analysis, &sol.placements, puzzle.pieces.len());
            assert!(
                result.is_some(),
                "{file_name}: saved solution #{i} failed disassembly"
            );
        }
    }
}

#[test]
fn golden_1pbb() {
    verify_golden("1pbb.puz");
}

#[test]
fn golden_simple() {
    verify_golden("Simple.puz");
}

#[test]
fn golden_dnorty() {
    verify_golden("dnorty.puz");
}

#[test]
fn golden_checkerboard() {
    verify_golden("checkerboard.puz");
}

#[test]
fn regression_duplicate_groups_and_progress() {
    use puzzlesolver_core::{IncrementalSolver, Int3D, Puzzle, StepStatus, VoxelGrid};

    // Synthetic 3x2x2 box with 3 duplicate piece groups (2 identical L-triominoes,
    // 2 identical 2x1x1 bars, 2 identical 1x1x1 cubes = 12 voxels).
    let mut puzzle = Puzzle::new();
    let mut res = VoxelGrid::new(Int3D::new(3, 2, 2));
    for z in 0..2 {
        for y in 0..2 {
            for x in 0..3 {
                res.set(x, y, z, 1);
            }
        }
    }
    puzzle.result = res;
    puzzle.options.disassemble = true;
    puzzle.options.save_solutions = true;

    let make_l = |id: u8| {
        let mut g = VoxelGrid::new(Int3D::new(2, 2, 1));
        g.set(0, 0, 0, id);
        g.set(1, 0, 0, id);
        g.set(0, 1, 0, id);
        g
    };
    let make_bar = |id: u8| {
        let mut g = VoxelGrid::new(Int3D::new(2, 1, 1));
        g.set(0, 0, 0, id);
        g.set(1, 0, 0, id);
        g
    };
    let make_cube = |id: u8| {
        let mut g = VoxelGrid::new(Int3D::new(1, 1, 1));
        g.set(0, 0, 0, id);
        g
    };
    puzzle.pieces = vec![
        make_l(1),
        make_l(2),
        make_bar(3),
        make_bar(4),
        make_cube(5),
        make_cube(6),
    ];

    let mut solver = IncrementalSolver::new(&puzzle).expect("init duplicate-group solver");

    // Verify every duplicate group occupies a contiguous slice in `sorted_indices`,
    // starting with its canonical representative (`group_count > 0`).
    let mut i = 0;
    let mut groups_of_two = 0;
    while i < solver.analysis.sorted_indices.len() {
        let rep = &solver.analysis.pieces[solver.analysis.sorted_indices[i]];
        assert!(
            rep.group_count > 0,
            "expected canonical representative at sorted slot {i}"
        );
        if rep.group_count == 2 {
            groups_of_two += 1;
        }
        for offset in 1..rep.group_count {
            let dup = &solver.analysis.pieces[solver.analysis.sorted_indices[i + offset]];
            assert_eq!(
                dup.canonical_index, rep.canonical_index,
                "duplicate piece at sorted slot {} does not match group {}",
                i + offset,
                rep.canonical_index
            );
            assert_eq!(dup.group_count, 0);
        }
        i += rep.group_count;
    }
    assert_eq!(groups_of_two, 3, "expected 3 duplicate groups of size 2");

    let mut found_any = false;
    for _ in 0..10 {
        let status = solver.step_budget(2048);
        if solver.stats.solutions_disassembled > 0 {
            found_any = true;
            break;
        }
        if status == StepStatus::Finished {
            break;
        }
    }
    assert!(found_any, "expected duplicate-group puzzle to find disassemblable solutions");
}

#[test]
fn top_n_solution_cap_keeps_fewest_moves() {
    use puzzlesolver_core::{IncrementalSolver, StepStatus};

    let puzzle = parse_puz_file(test_data_path("Soma.puz")).expect("parse Soma.puz");
    let mut solver = IncrementalSolver::new(&puzzle)
        .expect("init Soma.puz solver")
        .with_max_saved_solutions(Some(10));

    for _ in 0..20 {
        if solver.step_budget(2048) == StepStatus::Finished {
            break;
        }
    }
    assert!(
        solver.stats.solutions_disassembled > 10,
        "expected more than 10 unique solutions, got {}",
        solver.stats.solutions_disassembled
    );
    assert_eq!(solver.solutions.len(), 10, "expected retained solutions capped at 10");
    assert!(
        solver
            .solutions
            .windows(2)
            .all(|w| w[0].shifts.len() <= w[1].shifts.len()),
        "expected retained solutions sorted by fewest moves first"
    );
}

#[test]
fn solution_limits_keeps_easiest_and_hardest() {
    use puzzlesolver_core::{IncrementalSolver, SolutionLimits, StepStatus};

    let puzzle = parse_puz_file(test_data_path("Soma.puz")).expect("parse Soma.puz");
    let mut uncapped = IncrementalSolver::new(&puzzle).expect("init uncapped Soma.puz solver");
    let mut capped = IncrementalSolver::new(&puzzle)
        .expect("init capped Soma.puz solver")
        .with_solution_limits(Some(SolutionLimits::new(5, 5)));

    for _ in 0..20 {
        let s1 = uncapped.step_budget(2048);
        let s2 = capped.step_budget(2048);
        if s1 == StepStatus::Finished || s2 == StepStatus::Finished {
            break;
        }
    }
    assert!(
        uncapped.solutions.len() > 10,
        "expected more than 10 unique solutions, got {}",
        uncapped.solutions.len()
    );
    assert_eq!(capped.solutions.len(), 10);

    let mut all_moves: Vec<usize> = uncapped.solutions.iter().map(|s| s.shifts.len()).collect();
    all_moves.sort_unstable();
    let expected: Vec<usize> = all_moves
        .iter()
        .take(5)
        .chain(all_moves.iter().rev().take(5).rev())
        .copied()
        .collect();
    let actual: Vec<usize> = capped.solutions.iter().map(|s| s.shifts.len()).collect();
    assert_eq!(actual, expected);
}

#[test]
fn regression_outer_limits_has_no_outer_holes() {
    use puzzlesolver_core::{IncrementalSolver, Int3D, Puzzle, StepStatus, VoxelGrid};

    // Synthetic 3x3x3 cube with outer shell required (26 voxels) and 1 optional interior voxel (1,1,1).
    // 6 bars of 3x1x1 (18 voxels) + 4 bars of 2x1x1 (8 voxels) = 26 voxels.
    let mut puzzle = Puzzle::new();
    let max = Int3D::new(3, 3, 3);
    let mut res = VoxelGrid::new(max);
    let mut edge = VoxelGrid::new(max);
    for z in 0..3 {
        for y in 0..3 {
            for x in 0..3 {
                res.set(x, y, z, 1);
                if x == 0 || x == 2 || y == 0 || y == 2 || z == 0 || z == 2 {
                    edge.set(x, y, z, 1);
                }
            }
        }
    }
    puzzle.result = res;
    puzzle.edge = edge;
    puzzle.edge_edited = true;
    puzzle.options.disassemble = false;
    puzzle.options.save_solutions = true;

    for i in 0..6u8 {
        let mut g = VoxelGrid::new(Int3D::new(3, 1, 1));
        g.set(0, 0, 0, i + 1);
        g.set(1, 0, 0, i + 1);
        g.set(2, 0, 0, i + 1);
        puzzle.pieces.push(g);
    }
    for i in 6..10u8 {
        let mut g = VoxelGrid::new(Int3D::new(2, 1, 1));
        g.set(0, 0, 0, i + 1);
        g.set(1, 0, 0, i + 1);
        puzzle.pieces.push(g);
    }

    let mut solver = IncrementalSolver::new(&puzzle)
        .expect("init outer-limits solver")
        .with_max_saved_solutions(Some(50));

    assert_eq!(
        solver.analysis.edge_offsets.len(),
        26,
        "expected all 26 outer shell voxels of 3x3x3 cube to be required"
    );

    for _ in 0..25 {
        let status = solver.step_budget(2048);
        if solver.solutions.len() >= 5 || status == StepStatus::Finished {
            break;
        }
    }

    assert!(
        !solver.solutions.is_empty(),
        "expected at least one solution for outer-limits 3x3x3 cube"
    );
    assert!(
        solver
            .solutions
            .iter()
            .all(|sol| solver.analysis.edge_offsets.iter().all(|&off| sol.grid.data[off as usize] != 0)),
        "found solution with hole on outer surface"
    );
}

#[test]
fn placements_generate_roundtrip_and_restrict_dnorty() {
    use puzzlesolver_core::{
        analyze_puzzle, generate_placements_from_pieces, IncrementalSolver, StepStatus,
    };
    use puzzlesolver_io::{parse_puz_bytes, serialize_puz_bytes};

    let mut puzzle = parse_puz_file(test_data_path("dnorty.puz")).expect("parse dnorty.puz");

    // Generate from bounding boxes -> 6 orthogonal 2x2x8 rod volumes (32 voxels each).
    let bounds_vols = puzzle.generate_placements_from_solution(0, true);
    assert_eq!(bounds_vols.len(), 6);
    for pv in &bounds_vols {
        assert_eq!(pv.max, puzzle.result.max);
        assert_eq!(pv.count_nonzero(), 32);
    }

    // Generate from analyzed legal placements OR'ed together per bounding box -> 6 distinct slots.
    let or_vols = generate_placements_from_pieces(&puzzle).expect("generate from pieces");
    assert_eq!(or_vols.len(), 6);
    let counts: Vec<usize> = or_vols.iter().map(|pv| pv.count_nonzero()).collect();
    eprintln!("dnorty OR'd placement voxel counts: {counts:?}");
    for (pv, piece) in or_vols.iter().zip(puzzle.pieces.iter()) {
        assert_eq!(pv.max, puzzle.result.max);
        // OR'ing multiple legal placements per slot must cover at least as many voxels as one piece.
        assert!(pv.count_nonzero() >= piece.count_nonzero());
    }

    // Round-trip through .puz serializer/parser.
    puzzle.placement_volumes = bounds_vols;
    let bytes = serialize_puz_bytes(&puzzle);
    let reparsed = parse_puz_bytes(&bytes).expect("reparse dnorty with placements");
    assert_eq!(reparsed.placement_volumes.len(), 6);
    for (a, b) in puzzle
        .placement_volumes
        .iter()
        .zip(reparsed.placement_volumes.iter())
    {
        assert_eq!(a.max, b.max);
        assert_eq!(a.data, b.data);
    }

    // Symmetric 6-rod bounds keep exact valid placement symmetry pruning and solve cleanly.
    let restricted_analysis = analyze_puzzle(&reparsed).expect("restricted dnorty analysis");
    let restricted_total_placements: usize = restricted_analysis
        .pieces
        .iter()
        .map(|p| p.placements.len())
        .sum();
    assert!(
        restricted_total_placements > 0 && restricted_total_placements < 72,
        "expected sound symmetry pruning on dnorty 6-rod bounds (got {restricted_total_placements})"
    );

    let mut solver_puzzle = reparsed;
    solver_puzzle.placement_volumes = or_vols;
    solver_puzzle.options.disassemble = true;
    solver_puzzle.options.save_solutions = true;
    let mut solver = IncrementalSolver::new(&solver_puzzle).expect("init OR-placement solver");
    assert_eq!(solver.step_budget(200_000), StepStatus::Finished);
    assert!(
        solver.stats.solutions_disassembled > 0,
        "expected OR-placement dnorty to still find disassemblable solutions"
    );
}

#[test]
fn generator_produces_valid_disassemblable_notchable_6_piece_burrs() {
    use puzzlesolver_core::{
        extract_pieces_from_solution, first_piece_shift_level, GeneratorOptions,
        IncrementalGenerator, StepStatus,
    };

    let mut puzzle = parse_puz_file(test_data_path("dnorty.puz")).expect("parse dnorty.puz");
    puzzle.placement_volumes = puzzle.generate_placements_from_solution(0, true);
    assert_eq!(puzzle.placement_volumes.len(), 6);

    let opts = GeneratorOptions {
        require_connected: true,
        disassemble_only: true,
        notchable_only: true,
        allow_empty: false,
        max_empty_voxels: 0,
        min_piece_voxels: 1,
        min_move_level: 1,
        max_saved: 50,
        deduplicate: true,
        randomized: false,
        seed: 42,
        ..Default::default()
    };
    let t0 = std::time::Instant::now();
    let mut gen = IncrementalGenerator::new(&puzzle, opts).expect("init generator");
    let status = gen.step_budget(10_000_000);
    let elapsed_ms = t0.elapsed().as_millis();
    assert_eq!(status, StepStatus::Finished, "expected exhaustive 6-piece notchable search to finish quickly");
    let unique_saved = gen.stats.unique_disassemblable;
    eprintln!(
        "EXHAUSTIVE 6-piece notchable solid burr: checked={}, pruned={}, disasm={}, dup={}, unique_disasm={}, saved={}, best_level=L{}, best_moves={}, elapsed={}ms",
        gen.stats.checked,
        gen.stats.pruned,
        gen.stats.valid_disassemblable,
        gen.stats.duplicates_skipped,
        unique_saved,
        gen.solutions.len(),
        gen.stats.best_level,
        gen.stats.best_moves,
        elapsed_ms
    );
    assert_eq!(
        unique_saved, 314,
        "expected exact Bill Cutler & Tom O'Beirne count of 314 unique solid notchable 6-piece burrs"
    );
    assert!(
        !gen.solutions.is_empty(),
        "expected generator to discover valid notchable 6-piece burrs"
    );

    let best = &gen.solutions[0];
    assert!(first_piece_shift_level(best) >= 1);
    assert!(best.shifts.len() > 1);
    let extracted = extract_pieces_from_solution(best);
    assert_eq!(extracted.len(), 6);
    for p in &extracted {
        assert!(p.count_nonzero() >= 1);
    }
}

#[test]
#[ignore]
fn cutler_general_solid_6_piece_burr() {
    use puzzlesolver_core::{GeneratorOptions, IncrementalGenerator, StepStatus};

    let mut puzzle = parse_puz_file(test_data_path("dnorty.puz")).expect("parse dnorty.puz");
    puzzle.placement_volumes = puzzle.generate_placements_from_solution(0, true);

    let opts = GeneratorOptions {
        require_connected: true,
        disassemble_only: true,
        notchable_only: false,
        allow_empty: false,
        max_empty_voxels: 0,
        min_piece_voxels: 1,
        min_move_level: 1,
        max_saved: 50,
        deduplicate: true,
        randomized: false,
        seed: 1,
        ..Default::default()
    };
    let t0 = std::time::Instant::now();
    let mut gen = IncrementalGenerator::new(&puzzle, opts).expect("init general generator");
    loop {
        if gen.step_budget(50_000) == StepStatus::Finished {
            break;
        }
        if t0.elapsed().as_secs() >= 60 {
            eprintln!(
                "TIMEOUT 60s: progress={:.2}%, checked={}, pruned={}, disasm={}, dup={}, unique_disasm={}, best_level=L{}, best_moves={}",
                gen.stats.progress as f64 / 1000.0,
                gen.stats.checked,
                gen.stats.pruned,
                gen.stats.valid_disassemblable,
                gen.stats.duplicates_skipped,
                gen.stats.unique_disassemblable,
                gen.stats.best_level,
                gen.stats.best_moves
            );
            return;
        }
    }
    let elapsed_ms = t0.elapsed().as_millis();
    let unique = gen.stats.unique_disassemblable;
    eprintln!(
        "GENERAL SOLID 6-piece burr DONE in {}ms: checked={}, pruned={}, disasm={}, dup={}, unique_disasm={}, best_level=L{}, best_moves={}",
        elapsed_ms,
        gen.stats.checked,
        gen.stats.pruned,
        gen.stats.valid_disassemblable,
        gen.stats.duplicates_skipped,
        unique,
        gen.stats.best_level,
        gen.stats.best_moves
    );
    assert_eq!(
        unique, 119_979,
        "expected exact Bill Cutler count of 119,979 unique solid 6-piece burrs"
    );
}

#[test]
#[ignore]
fn cutler_holey_notchable_6_piece_burr() {
    use puzzlesolver_core::{GeneratorOptions, IncrementalGenerator, StepStatus};

    let mut puzzle = parse_puz_file(test_data_path("dnorty.puz")).expect("parse dnorty.puz");
    puzzle.placement_volumes = puzzle.generate_placements_from_solution(0, true);

    for max_empty in [1usize, 2, 3, 4, 32] {
        let opts = GeneratorOptions {
            require_connected: true,
            disassemble_only: true,
            notchable_only: true,
            allow_empty: true,
            max_empty_voxels: max_empty,
            min_piece_voxels: 1,
            min_move_level: 1,
            max_saved: 20,
            deduplicate: true,
            randomized: false,
            seed: 1,
            ..Default::default()
        };
        let t0 = std::time::Instant::now();
        let mut gen = IncrementalGenerator::new(&puzzle, opts).expect("init holey notchable gen");
        let mut timed_out = false;
        loop {
            if gen.step_budget(50_000) == StepStatus::Finished {
                break;
            }
            if t0.elapsed().as_secs() >= 20 {
                timed_out = true;
                break;
            }
        }
        let elapsed_ms = t0.elapsed().as_millis();
        let tag = if timed_out {
            format!("TIMEOUT progress={:.2}%", gen.stats.progress as f64 / 1000.0)
        } else {
            "DONE".to_string()
        };
        eprintln!(
            "HOLEY NOTCHABLE max_empty={:2} [{} in {}ms]: checked={}, pruned={}, disasm={}, dup={}, unique_disasm={}, best_level=L{}, best_moves={}",
            max_empty,
            tag,
            elapsed_ms,
            gen.stats.checked,
            gen.stats.pruned,
            gen.stats.valid_disassemblable,
            gen.stats.duplicates_skipped,
            gen.stats.unique_disassemblable,
            gen.stats.best_level,
            gen.stats.best_moves
        );
        if timed_out {
            break;
        }
    }
}

#[cfg(feature = "gpu")]
#[test]
#[ignore]
fn cutler_holey_notchable_gpu_exact_parity() {
    use puzzlesolver_core::{GeneratorOptions, IncrementalGenerator, StepStatus};

    let mut puzzle = parse_puz_file(test_data_path("dnorty.puz")).expect("parse dnorty.puz");
    puzzle.placement_volumes = puzzle.generate_placements_from_solution(0, true);

    let expected = [(1usize, 3_056u64), (2, 17_925), (3, 76_661), (4, 253_797)];
    for (max_empty, target_unique) in expected {
        let opts = GeneratorOptions {
            require_connected: true,
            disassemble_only: true,
            notchable_only: true,
            allow_empty: true,
            max_empty_voxels: max_empty,
            min_piece_voxels: 1,
            min_move_level: 1,
            max_saved: 20,
            deduplicate: true,
            randomized: false,
            seed: 1,
            use_gpu: true,
            ..Default::default()
        };
        let t0 = std::time::Instant::now();
        let gen = IncrementalGenerator::new(&puzzle, opts).expect("init holey notchable gen");
        assert!(gen.supports_gpu_exact_cover());
        assert!(gen.has_gpu_holey_orbits());
        let gpu = gen.create_gpu_exact_cover_engine().expect("create GPU engine");
        let items = gen.initial_gpu_holey_orbit_work_items();
        let mut worker = gen.clone_fresh_worker();
        let mut tasks = Vec::new();
        let mut total_tasks = 0usize;
        let mut total_survivors = 0usize;
        let mut total_checked = 0u64;
        let mut total_unique = 0u64;
        let mut best_level = 0usize;
        let mut best_moves = 0usize;
        let mut gpu_ms = 0u128;
        for it in &items {
            if !worker.reset_to_exact_cover_item(it) {
                continue;
            }
            loop {
                tasks.clear();
                let status = worker.collect_gpu_exact_cover_tasks(2_048, &mut tasks);
                if !tasks.is_empty() {
                    total_tasks += tasks.len();
                    let tg = std::time::Instant::now();
                    let batch = gpu.evaluate_batch(&tasks).expect("GPU evaluate_batch");
                    gpu_ms += tg.elapsed().as_millis();
                    total_survivors += batch.survivors.len();
                    worker.apply_gpu_batch_counts(
                        batch.checked,
                        batch.duplicates_skipped,
                        batch.pruned_locked,
                    );
                    for ch in &batch.survivors {
                        worker.evaluate_gpu_survivor(ch);
                    }
                }
                if status == StepStatus::Finished {
                    break;
                }
            }
            total_checked += worker.stats.checked;
            total_unique += worker.stats.unique_disassemblable;
            if worker.stats.best_level > best_level
                || (worker.stats.best_level == best_level && worker.stats.best_moves > best_moves)
            {
                best_level = worker.stats.best_level;
                best_moves = worker.stats.best_moves;
            }
        }
        let elapsed_ms = t0.elapsed().as_millis();
        eprintln!(
            "GPU-ORBIT [{}] max_empty={}: unique={} (target={}), checked={}, survivors={}, tasks={}, total={}ms (gpu={}ms), best=L{} ({}m)",
            gpu.adapter_name(),
            max_empty,
            total_unique,
            target_unique,
            total_checked,
            total_survivors,
            total_tasks,
            elapsed_ms,
            gpu_ms,
            best_level,
            best_moves,
        );
        assert_eq!(
            total_unique, target_unique,
            "GPU Holey First-Move exact-cover must match Bill Cutler count for max_empty={max_empty}"
        );
    }
}

#[test]
#[ignore]
fn cutler_holey_notchable_full_parallel() {
    use puzzlesolver_core::{GeneratorOptions, IncrementalGenerator, StepStatus};

    let mut puzzle = parse_puz_file(test_data_path("dnorty.puz")).expect("parse dnorty.puz");
    puzzle.placement_volumes = puzzle.generate_placements_from_solution(0, true);

    let opts = GeneratorOptions {
        require_connected: true,
        disassemble_only: true,
        notchable_only: true,
        allow_empty: true,
        max_empty_voxels: 32,
        min_piece_voxels: 1,
        min_move_level: 1,
        max_saved: 20,
        deduplicate: true,
        randomized: false,
        seed: 1,
        ..Default::default()
    };

    let t0 = std::time::Instant::now();
    let probe = IncrementalGenerator::new(&puzzle, opts.clone()).expect("probe gen");
    let root_count = probe.root_pattern_count();
    let mut tasks: Vec<(usize, usize)> = Vec::new();
    for r in 0..root_count {
        let cc = probe.root_child_count(r);
        for c in 0..cc {
            tasks.push((r, c));
        }
    }
    let total_units = tasks.len();
    eprintln!(
        "HOLEY NOTCHABLE FULL: expanded {} root patterns into {} depth-1 tasks in {}ms",
        root_count,
        total_units,
        t0.elapsed().as_millis()
    );
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(total_units.max(1));

    // Fine-grained atomic work-stealing across depth-1 `(root, child)` tasks!
    let next_idx = std::sync::atomic::AtomicUsize::new(0);
    let done_cnt = std::sync::atomic::AtomicUsize::new(0);
    let tasks_ref = &tasks;
    let results: Vec<IncrementalGenerator> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                let p = &puzzle;
                let o = opts.clone();
                let next = &next_idx;
                let done = &done_cnt;
                s.spawn(move || {
                    let mut acc = IncrementalGenerator::new(p, o.clone())
                        .expect("init acc")
                        .with_root_range(0, 0);
                    loop {
                        let ti = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if ti >= total_units {
                            break;
                        }
                        let (r, c) = tasks_ref[ti];
                        let mut g = IncrementalGenerator::new(p, o.clone()).expect("init shard");
                        if g.restrict_to_root_child(r, c) {
                            while g.step_budget(200_000) == StepStatus::Running {}
                        }
                        let d = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                        if d % 500 == 0 || d == total_units {
                            eprintln!(
                                "  progress: {}/{} tasks done in {}ms (task ({},{}) unique={})",
                                d,
                                total_units,
                                t0.elapsed().as_millis(),
                                r,
                                c,
                                g.stats.unique_disassemblable
                            );
                        }
                        acc.merge_from(g);
                    }
                    acc
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });

    let mut total = probe.with_root_range(0, 0);
    for g in results {
        total.merge_from(g);
    }
    let elapsed_ms = t0.elapsed().as_millis();
    eprintln!(
        "HOLEY NOTCHABLE FULL (max_empty=32, {} threads) DONE in {}ms: checked={}, pruned={}, disasm={}, dup={}, unique_disasm={}, best_level=L{}, best_moves={}",
        threads,
        elapsed_ms,
        total.stats.checked,
        total.stats.pruned,
        total.stats.valid_disassemblable,
        total.stats.duplicates_skipped,
        total.stats.unique_disassemblable,
        total.stats.best_level,
        total.stats.best_moves
    );
    let levels: Vec<String> = (1..16)
        .filter(|&l| total.stats.level_counts[l] > 0)
        .map(|l| format!("L{}={}", l, total.stats.level_counts[l]))
        .collect();
    eprintln!("  By level: {}", levels.join(", "));
    let holes: Vec<String> = (0..33)
        .filter(|&h| total.stats.hole_counts[h] > 0)
        .map(|h| format!("h{}={}", h, total.stats.hole_counts[h]))
        .collect();
    eprintln!("  By holes: {}", holes.join(", "));
}

#[test]
fn bumped_placement_accepts_16_overlap_voxels() {
    use puzzlesolver_core::{GeneratorOptions, IncrementalGenerator};

    let base = parse_puz_file(test_data_path("dnorty.puz")).expect("parse dnorty.puz");
    let mut p = base.clone();
    p.placement_volumes = base.generate_placements_from_solution(0, true);
    for (x, y, z) in [(3, 3, 1), (3, 4, 1), (4, 3, 1), (4, 4, 1)] {
        p.placement_volumes[2].set(x, y, z, 3);
    }
    let opts = GeneratorOptions {
        require_connected: true,
        disassemble_only: true,
        notchable_only: false,
        allow_empty: false,
        max_empty_voxels: 0,
        min_piece_voxels: 1,
        min_move_level: 1,
        max_saved: 10,
        deduplicate: true,
        randomized: false,
        seed: 1,
        ..Default::default()
    };
    let mut gen = IncrementalGenerator::new(&p, opts).expect("16 overlap voxels should now work");
    let _ = gen.step_budget(5_000);
    assert!(gen.stats.checked > 0);
}

#[test]
fn planar_crossing_placements_report_conflict_and_dd_generate_produces_puzzles() {
    use puzzlesolver_core::{
        first_piece_shift_level, GeneratorOptions, IncrementalGenerator, Int3D, Puzzle, VoxelGrid,
    };

    // 1. Synthetic 1-voxel-thick planar crossing: two perpendicular 5x3x1 bars crossing on y=0.
    let max = Int3D::new(5, 1, 5);
    let mut bar_x = VoxelGrid::new(max);
    let mut bar_z = VoxelGrid::new(max);
    let mut res = VoxelGrid::new(max);
    for x in 0..5 {
        for z in 1..4 {
            bar_x.set(x, 0, z, 1);
            res.set(x, 0, z, 1);
        }
    }
    for z in 0..5 {
        for x in 1..4 {
            bar_z.set(x, 0, z, 2);
            res.set(x, 0, z, 1);
        }
    }
    let mut planar = Puzzle::new();
    planar.result = res;
    planar.placement_volumes = vec![bar_x, bar_z];
    let err = match IncrementalGenerator::new(&planar, GeneratorOptions::default()) {
        Ok(_) => panic!("expected planar-crossing placements to be rejected"),
        Err(e) => e,
    };
    assert!(
        err.contains("P1 & P2"),
        "expected error to name conflicting pair P1 & P2, got: {err}"
    );

    // 2. Updated test-data/dd_generate.puz (12 full 3x2x7 placements, 30 removable voxels/slot).
    let puzzle = parse_puz_file(test_data_path("dd_generate.puz")).expect("parse dd_generate.puz");

    // Verify an explicit tight non-notchable limit (16) rejects cleanly when Notchable only is off,
    // and that check_generator_workload warns on the 30-voxel overlap in Exhaustive mode.
    let tight_non_notch = GeneratorOptions {
        search_mode: puzzlesolver_core::GeneratorSearchMode::Exhaustive,
        notchable_only: false,
        max_non_notchable_voxels: 16,
        ..Default::default()
    };
    assert!(puzzlesolver_core::check_generator_workload(&puzzle, &tight_non_notch).is_some());
    let err_nn = match IncrementalGenerator::new(&puzzle, tight_non_notch) {
        Ok(_) => panic!("expected 30 removable voxels to exceed explicit limit 16"),
        Err(e) => e,
    };
    assert!(
        err_nn.contains("30 removable overlap voxels"),
        "unexpected non-notchable error: {err_nn}"
    );

    // Non-notchable generation with overridden limit (30) and empty voxels (60) produces valid
    // disassemblable 12-piece puzzles via constructive large-puzzle mode.
    let opts_general = GeneratorOptions {
        notchable_only: false,
        max_non_notchable_voxels: 30,
        allow_empty: true,
        max_empty_voxels: 60,
        disassemble_only: true,
        max_saved: 10,
        seed: 42,
        ..Default::default()
    };
    let mut gen_general = IncrementalGenerator::new(&puzzle, opts_general)
        .expect("dd_generate.puz non-notchable should initialize");
    for _ in 0..10 {
        gen_general.step_budget(64);
        if gen_general.solutions.len() >= 5 {
            break;
        }
    }
    eprintln!(
        "dd_generate.puz (Notchable OFF, max_empty=60): checked={}, disasm={}, unique={}, saved={}, best=L{} ({}m)",
        gen_general.stats.checked,
        gen_general.stats.valid_disassemblable,
        gen_general.stats.unique_disassemblable,
        gen_general.solutions.len(),
        gen_general.stats.best_level,
        gen_general.stats.best_moves
    );
    assert!(
        !gen_general.solutions.is_empty(),
        "expected dd_generate.puz (Notchable OFF) to generate disassemblable puzzles"
    );
    assert!(first_piece_shift_level(&gen_general.solutions[0]) >= 1);

    // Notchable generation with raised max_notchable_combinations (2,000,000) and max_empty=60
    // also produces valid disassemblable 12-piece notchable puzzles!
    let opts_notchable = GeneratorOptions {
        notchable_only: true,
        max_notchable_combinations: 2_000_000,
        allow_empty: true,
        max_empty_voxels: 60,
        disassemble_only: true,
        max_saved: 10,
        seed: 42,
        ..Default::default()
    };
    let mut gen_notchable = IncrementalGenerator::new(&puzzle, opts_notchable)
        .expect("dd_generate.puz notchable should initialize");
    for _ in 0..20 {
        gen_notchable.step_budget(64);
        if gen_notchable.solutions.len() >= 5 {
            break;
        }
    }
    eprintln!(
        "dd_generate.puz (Notchable ON, max_empty=60): checked={}, disasm={}, unique={}, saved={}, best=L{} ({}m)",
        gen_notchable.stats.checked,
        gen_notchable.stats.valid_disassemblable,
        gen_notchable.stats.unique_disassemblable,
        gen_notchable.solutions.len(),
        gen_notchable.stats.best_level,
        gen_notchable.stats.best_moves
    );
    assert!(
        !gen_notchable.solutions.is_empty(),
        "expected dd_generate.puz (Notchable ON) to generate disassemblable puzzles"
    );
    assert!(first_piece_shift_level(&gen_notchable.solutions[0]) >= 1);
}

#[test]
fn burr_l12_1_and_2_solve_at_level_10_with_collision_free_simultaneous_moves() {
    use puzzlesolver_core::{disassembly_level, disassembly_stage_levels, Int3D};
    use std::collections::HashSet;

    fn verify_collision_free_trajectory(
        sol: &puzzlesolver_core::PuzzleSolution,
        piece_count: usize,
    ) {
        // Extract initial piece voxels from sol.grid.
        let mut piece_voxels: Vec<Vec<Int3D>> = vec![Vec::new(); piece_count];
        for z in 0..sol.grid.max.z {
            for y in 0..sol.grid.max.y {
                for x in 0..sol.grid.max.x {
                    let v = sol.grid.get(x, y, z);
                    if v >= 1 && (v as usize) <= piece_count {
                        piece_voxels[(v - 1) as usize].push(Int3D::new(x, y, z));
                    }
                }
            }
        }
        let mut pos = vec![Int3D::ZERO; piece_count];
        let mut removed = vec![false; piece_count];
        for (step_idx, sh) in sol.shifts.iter().enumerate().skip(1) {
            let steps = sh.delta.x.abs().max(sh.delta.y.abs()).max(sh.delta.z.abs());
            assert!(steps > 0, "step {step_idx} has zero delta");
            let unit = Int3D::new(
                sh.delta.x.signum(),
                sh.delta.y.signum(),
                sh.delta.z.signum(),
            );
            // Only axis-aligned single-axis moves are legal.
            assert_eq!(
                (unit.x != 0) as u8 + (unit.y != 0) as u8 + (unit.z != 0) as u8,
                1,
                "step {step_idx} is not axis-aligned: {:?}",
                sh.delta
            );
            for sub in 1..=steps {
                for &p1 in &sh.pieces {
                    pos[(p1 - 1) as usize] = pos[(p1 - 1) as usize].add(unit);
                }
                let mut occupied: HashSet<(i16, i16, i16)> = HashSet::new();
                for (pi, voxels) in piece_voxels.iter().enumerate() {
                    if removed[pi] {
                        continue;
                    }
                    let o = pos[pi];
                    for &v in voxels {
                        let p = (v.x + o.x, v.y + o.y, v.z + o.z);
                        assert!(
                            occupied.insert(p),
                            "voxel collision at step {step_idx} sub-step {sub} at {:?} (piece {})",
                            p,
                            pi + 1
                        );
                    }
                }
            }
            if sh.pieces.len() == 1
                && puzzlesolver_core::is_separation_shift(sh, sol.grid.max)
            {
                removed[(sh.pieces[0] - 1) as usize] = true;
            }
        }
    }

    for name in ["burr_L12_1.puz", "burr_L12_2.puz"] {
        let puzzle = parse_puz_file(test_data_path(name)).expect(name);
        let report = solve_puzzle(&puzzle).expect("solve");
        assert_eq!(report.solutions.len(), 1, "{name}: expected 1 unique solution");
        let sol = &report.solutions[0];
        let dl = disassembly_level(sol);
        let stages = disassembly_stage_levels(&sol.shifts, sol.grid.max);
        eprintln!(
            "{name}: {} (total {}m, stages {:?})",
            dl.format_label(),
            dl.total_moves,
            stages
        );
        assert_eq!(
            dl.first_separation, 10,
            "{name}: expected BurrTools Level 10, got {}",
            dl.format_label()
        );
        assert_eq!(dl.first_split_pieces, 1);
        assert_eq!(dl.total_moves, 15);
        verify_collision_free_trajectory(sol, puzzle.pieces.len());
    }
}

#[test]
fn generator_highest_total_moves_adds_results_on_666_245_6_piece() {
    use puzzlesolver_core::{
        disassembly_level, GeneratorSortBy, IncrementalGenerator, StepStatus,
    };

    let path = local_test_data_path("666_245_6_piece.puz");
    if !path.exists() {
        return;
    }
    let puzzle = parse_puz_file(path).expect("parse 666_245_6_piece.puz");
    let mut opts = puzzle
        .generator_options
        .clone()
        .expect("666_245_6_piece.puz has GENOPTIONS");
    opts.verify_unique = true;
    opts.verify_unique_min_level = 18;
    opts.min_move_level = 2;
    opts.sort_by = GeneratorSortBy::HighestTotalMoves;
    opts.max_sample_attempts = 20_000;

    let mut gen = IncrementalGenerator::new(&puzzle, opts).expect("init generator");
    while gen.step_budget(256) == StepStatus::Running {}

    assert!(
        !gen.solutions.is_empty(),
        "HighestTotalMoves should add high-move results even when verify_unique_min_level=18 \
         (checked={}, valid_dis={}, best_level={}, best_moves={})",
        gen.stats.checked,
        gen.stats.valid_disassemblable,
        gen.stats.best_level,
        gen.stats.best_moves
    );
    for sol in &gen.solutions {
        let dl = disassembly_level(sol);
        assert!(
            dl.total_moves >= 18,
            "every retained solution must meet verify_unique_min_level=18 in total moves, got L{}/{}m",
            dl.first_separation,
            dl.total_moves
        );
        assert!(
            dl.first_separation >= 2,
            "every retained solution must still respect min_move_level=2, got L{}",
            dl.first_separation
        );
    }
}
