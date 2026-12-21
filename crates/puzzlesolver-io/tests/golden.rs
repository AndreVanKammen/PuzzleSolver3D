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
