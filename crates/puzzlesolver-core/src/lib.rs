pub mod analysis;
pub mod generator;
#[cfg(feature = "gpu")]
pub mod gpu_gen;
pub mod shapes;
pub mod solver;
pub mod types;
pub mod uniqueness;

/// Query whether a hardware GPU compute adapter is available for accelerated puzzle generation.
/// Returns the adapter name (e.g. `"NVIDIA GeForce RTX 4090"`) on native builds with the `gpu`
/// feature enabled, or `None` otherwise (including `wasm32`).
pub fn gpu_adapter_name() -> Option<String> {
    #[cfg(feature = "gpu")]
    {
        gpu_gen::gpu_adapter_name()
    }
    #[cfg(not(feature = "gpu"))]
    {
        None
    }
}

pub use analysis::{
    analyze_puzzle, generate_placements_from_pieces, AnalysisError, AnalysisResult, AnalyzedPiece,
    RotationOffsets,
};
pub use generator::{
    canonical_move_signature, check_generator_workload, checkpoint_fingerprint,
    coalesce_exact_cover_items, coalesce_first_move_items, extract_pieces_from_solution,
    extract_pieces_from_solution_oriented, first_piece_shift_level, max_variable_empty_voxels,
    orient_piece_canonical, orient_piece_for_3d_print, pack_solution_rank,
    pack_solution_rank_by, solution_piece_faces, solution_quality_key, solution_quality_key_by,
    solution_rank_u64, solution_rank_u64_by, ExactCoverWorkItem, FirstMoveWorkItem,
    GeneratorCheckpoint, GeneratorCheckpointKind, GeneratorOptions, GeneratorSearchMode,
    GeneratorSortBy, GeneratorStats, GeneratorWorkloadWarning, IncrementalGenerator,
    CHECKPOINT_TOTAL_WEIGHT, DEFAULT_MAX_NON_NOTCHABLE_VOXELS, DEFAULT_MAX_NOTCHABLE_COMBINATIONS,
    DEFAULT_MAX_SAMPLE_ATTEMPTS,
};
pub use shapes::{
    match_result_shapes_for_pieces, standard_result_shapes, ResultShapeCategory, ResultShapeMatch,
    ResultShapePreset,
};
pub use solver::{
    disassemble_solution, solution_difficulty_key, solve_puzzle, AssemblyCandidate,
    DisassemblyWorker, IncrementalSolver, SolutionCollector, SolutionLimits, SolveReport,
    StepStatus, DEFAULT_MAX_EASIEST_SOLUTIONS, DEFAULT_MAX_HARDEST_SOLUTIONS,
    DEFAULT_MAX_SAVED_SOLUTIONS,
};
pub use types::{
    count_unique_rotations, disassembly_level, disassembly_level_of_shifts,
    disassembly_stage_levels, do_rot, is_duplicate_solution, is_separation_shift, offset_for_max,
    same_object_up_to_relabeling, xyz_from_offset, ConstraintColor, DisassemblyDiagnostics,
    DisassemblyLevel, Int3D, PiecePlacement, Puzzle,
    PuzzleSolution, PuzzleStats, SavedCameraClip, SavedCameraPose, SavedMovieData,
    SavedOverlayClip, SavedStepClip, SavedViewportKey, SavedVisibilityKey,
    ShiftEntry, SolveOptions, UniquenessReport,
    VoxelGrid, MAX_DATA_SIZE, MAX_DIM, MAX_MOVES_PER_PIECE, MAX_PIECES, MAX_PLACEMENTS,
    MAX_SOLUTION_STEPS_TOTAL, OUT_OF_PUZ_POS, SOLVE_ENGINE_VERSION,
};
pub use uniqueness::{
    analyze_critical_path, analyze_critical_path_cancellable, effective_edge_grid,
    effective_result_grid, grid_has_no_overhang, grid_is_notchable, piece_has_no_overhang,
    piece_is_notchable, refine_to_unique, verify_solution_uniqueness,
    verify_solution_uniqueness_cancellable, CriticalPathAnalysis, RefineOptions, RefineProgress,
    RefineResult, DEFAULT_UNIQUENESS_MAX_STEPS,
};
