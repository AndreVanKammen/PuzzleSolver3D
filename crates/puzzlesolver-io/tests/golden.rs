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
fn regression_dd_31_duplicate_groups_and_progress() {
    use puzzlesolver_core::{IncrementalSolver, StepStatus};

    let puzzle = parse_puz_file(test_data_path("dd 31.puz")).expect("parse dd 31.puz");
    let mut solver = IncrementalSolver::new(&puzzle).expect("init dd 31.puz solver");

    // Verify every duplicate group occupies a contiguous slice in `sorted_indices`,
    // starting with its canonical representative (`group_count > 0`).
    let mut i = 0;
    while i < solver.analysis.sorted_indices.len() {
        let rep = &solver.analysis.pieces[solver.analysis.sorted_indices[i]];
        assert!(
            rep.group_count > 0,
            "expected canonical representative at sorted slot {i}"
        );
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

    // Run several batches and confirm assemblies and disassemblable solutions are found cleanly.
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
    assert!(found_any, "expected dd 31.puz to find disassemblable solutions");
}

#[test]
fn top_n_solution_cap_keeps_fewest_moves() {
    use puzzlesolver_core::{IncrementalSolver, StepStatus};

    let puzzle = parse_puz_file(test_data_path("dd 31.puz")).expect("parse dd 31.puz");
    let mut solver = IncrementalSolver::new(&puzzle)
        .expect("init dd 31.puz solver")
        .with_max_saved_solutions(Some(10));

    for _ in 0..12 {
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
fn regression_altekube_outer_limits_has_no_outer_holes() {
    use puzzlesolver_core::{IncrementalSolver, StepStatus};

    let mut puzzle =
        parse_puz_file(test_data_path("altekube desgin Jerry J.puz")).expect("parse altekube");
    puzzle.options.outer_limits = true;
    puzzle.options.disassemble = false;
    puzzle.options.save_solutions = true;

    let mut solver = IncrementalSolver::new(&puzzle)
        .expect("init altekube solver")
        .with_max_saved_solutions(Some(50));

    assert_eq!(
        solver.analysis.edge_offsets.len(),
        296,
        "expected all 296 outer shell voxels of 8x8x8 cube to be required"
    );

    for _ in 0..25 {
        let status = solver.step_budget(2048);
        if solver.solutions.len() >= 5 || status == StepStatus::Finished {
            break;
        }
    }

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
        outer_limits: true,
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
        outer_limits: true,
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
            outer_limits: true,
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

#[test]
#[ignore]
fn cutler_holey_notchable_full_parallel() {
    use puzzlesolver_core::{GeneratorOptions, IncrementalGenerator, StepStatus};

    let mut puzzle = parse_puz_file(test_data_path("dnorty.puz")).expect("parse dnorty.puz");
    puzzle.placement_volumes = puzzle.generate_placements_from_solution(0, true);

    let opts = GeneratorOptions {
        outer_limits: true,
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
        outer_limits: true,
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
    };
    let mut gen = IncrementalGenerator::new(&p, opts).expect("16 overlap voxels should now work");
    let _ = gen.step_budget(5_000);
    assert!(gen.stats.checked > 0);
}
