pub mod analysis;
pub mod generator;
pub mod solver;
pub mod types;

pub use analysis::{
    analyze_puzzle, generate_placements_from_pieces, AnalysisError, AnalysisResult, AnalyzedPiece,
    RotationOffsets,
};
pub use generator::{
    extract_pieces_from_solution, first_piece_shift_level, GeneratorOptions, GeneratorStats,
    IncrementalGenerator, DEFAULT_MAX_NON_NOTCHABLE_VOXELS, DEFAULT_MAX_NOTCHABLE_COMBINATIONS,
    DEFAULT_MAX_SAMPLE_ATTEMPTS,
};
pub use solver::{
    disassemble_solution, solution_difficulty_key, solve_puzzle, AssemblyCandidate,
    DisassemblyWorker, IncrementalSolver, SolutionCollector, SolutionLimits, SolveReport,
    StepStatus, DEFAULT_MAX_EASIEST_SOLUTIONS, DEFAULT_MAX_HARDEST_SOLUTIONS,
    DEFAULT_MAX_SAVED_SOLUTIONS,
};
pub use types::{
    count_unique_rotations, do_rot, is_duplicate_solution, offset_for_max,
    same_object_up_to_relabeling, xyz_from_offset, Int3D, PiecePlacement, Puzzle, PuzzleSolution,
    PuzzleStats, SavedCameraPose, ShiftEntry, SolveOptions, VoxelGrid, MAX_DATA_SIZE, MAX_DIM,
    MAX_MOVES_PER_PIECE, MAX_PIECES, MAX_PLACEMENTS, MAX_SOLUTION_STEPS_TOTAL, OUT_OF_PUZ_POS,
    SOLVE_ENGINE_VERSION,
};
