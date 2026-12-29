pub mod burrtools;
pub mod cp1252;
pub mod gltf;
pub mod maker;
pub mod mesh_export;
pub mod puz;
pub mod url_share;

pub use burrtools::{
    cage_candidate_slots, detect_cage_slot, export_burrtools_with_report, grid_type_name,
    import_burrtools_problem, is_burrtools_bytes, parse_burrtools_bytes, parse_burrtools_file,
    write_burrtools_file, BtColor, BtColorPair, BtPlacement, BtProblem, BtProblemShape, BtSepState,
    BtSeparation, BtSolution, BtVoxel, BtVoxelShape, BurrToolsDocument, BurrToolsError,
    BurrToolsExportOptions, BurrToolsImportOptions, CompatibilityKind, CompatibilityNote,
    ConversionReport, RangeImportMode, BT_ROT_MATRICES, BT_TO_PS_ROT, PS_TO_BT_ROT,
};
pub use cp1252::{decode_cp1252, encode_cp1252, encode_cp1252_strict};
pub use gltf::{
    evaluate_solution_step, export_puzzle_glb, GltfAnimationSpec, GltfCameraSample,
    GltfExportOptions, GltfExportStats, GltfMaterialSpec, GltfTargetPreset, GltfTimelineSample,
};
pub use maker::{
    analyze_piece_woodworking, generate_cut_sheet_html, PieceCraftInfo, WoodworkingUnit,
};
pub use mesh_export::{
    build_piece_export_mesh, export_puzzle_stl, orient_grid_flat_for_printing, write_binary_stl,
    ExportMesh, MeshBuildParams, StlExportOptions, StlExportStats, StlLayout,
};
pub use puz::{
    parse_puz_bytes, parse_puz_file, parse_puz_str, serialize_puz, serialize_puz_bytes,
    write_puz_file, ParseError,
};
pub use url_share::{
    bits_per_cell, decode_solution_payload, decode_solution_url, encode_solution_payload,
    encode_solution_url, extract_puzzle_query_param, UrlShareError, SHARE_BASE_URL,
    URL_SHARE_FLAG_LAST_PIECE_IS_CAGE, URL_SHARE_FORMAT_VERSION,
};
