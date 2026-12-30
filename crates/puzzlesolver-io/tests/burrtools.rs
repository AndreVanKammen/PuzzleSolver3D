use std::fs;
use std::path::PathBuf;

use puzzlesolver_core::{
    analyze_puzzle, disassembly_level, disassembly_stage_levels, do_rot, xyz_from_offset, Int3D,
    SavedCameraPose, SavedMovieData, UniquenessReport, VoxelGrid,
};
use puzzlesolver_io::{
    export_burrtools_with_report, import_burrtools_problem, is_burrtools_bytes,
    parse_burrtools_bytes, parse_burrtools_file, parse_puz_file, BurrToolsError,
    BurrToolsExportOptions, BurrToolsImportOptions, CompatibilityKind, RangeImportMode,
};

fn bt_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("test-data")
        .join("local")
        .join("bur-tools")
}

fn puz_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("test-data")
}

fn verify_solution_placements_reconstruct_grid(
    puzzle: &puzzlesolver_core::Puzzle,
    label: &str,
) {
    for (si, sol) in puzzle.solutions.iter().enumerate() {
        assert_eq!(
            sol.placements.len(),
            puzzle.pieces.len(),
            "{label} sol {si}: placement count mismatch"
        );
        let mut rebuilt = VoxelGrid::new(sol.grid.max);
        for (pi, pl) in sol.placements.iter().enumerate() {
            assert_ne!(
                pl.rotation, 255,
                "{label} sol {si} piece {pi}: missing placement metadata"
            );
            let piece = &puzzle.pieces[pi];
            let origin = xyz_from_offset(sol.grid.max, pl.offset as usize);
            let p_nr = (pi + 1) as u8;
            for pz in 0..piece.max.z {
                for py in 0..piece.max.y {
                    for px in 0..piece.max.x {
                        if piece.get(px, py, pz) != 0 {
                            let (rp, _) = do_rot(pl.rotation, Int3D::new(px, py, pz), piece.max);
                            let dst = origin.add(rp);
                            assert_eq!(
                                rebuilt.get(dst.x, dst.y, dst.z),
                                0,
                                "{label} sol {si}: overlap at {dst:?}"
                            );
                            rebuilt.set(dst.x, dst.y, dst.z, p_nr);
                        }
                    }
                }
            }
        }
        assert_eq!(
            rebuilt, sol.grid,
            "{label} sol {si}: reconstructed grid does not match sol.grid"
        );
        if let Some(cage) = puzzle.aligned_cage(sol.grid.max) {
            for z in 0..sol.grid.max.z {
                for y in 0..sol.grid.max.y {
                    for x in 0..sol.grid.max.x {
                        assert!(
                            !(cage.get(x, y, z) != 0 && sol.grid.get(x, y, z) != 0),
                            "{label} sol {si}: piece voxel overlaps cage at ({x},{y},{z})"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn parses_all_21_burrtools_corpus_files() {
    let dir = bt_dir();
    if !dir.is_dir() {
        return;
    }
    let mut paths: Vec<PathBuf> = fs::read_dir(&dir)
        .expect("read test-data/bur-tools directory")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("xmpuzzle"))
        })
        .collect();
    paths.sort();

    assert_eq!(paths.len(), 21, "expected 21 .xmpuzzle files");

    let mut cube_count = 0usize;
    let mut non_cube_count = 0usize;

    for path in &paths {
        let raw = fs::read(path).expect("read bytes");
        assert!(
            is_burrtools_bytes(&raw),
            "is_burrtools_bytes failed on {}",
            path.display()
        );
        let doc = parse_burrtools_file(path)
            .unwrap_or_else(|e| panic!("failed to parse {}: {e}", path.display()));
        if doc.grid_type == 0 {
            cube_count += 1;
        } else {
            non_cube_count += 1;
            let err = import_burrtools_problem(&doc, &BurrToolsImportOptions::default())
                .expect_err("non-cube grid must fail import");
            assert!(
                matches!(err, BurrToolsError::UnsupportedGridType { .. }),
                "expected UnsupportedGridType for {}, got {err}",
                path.display()
            );
        }
    }

    assert_eq!(cube_count, 10, "expected 10 cube-grid files");
    assert_eq!(non_cube_count, 11, "expected 11 non-cube files");
}

#[test]
fn prisgon_cp1252_comment_decodes_cleanly() {
    if !bt_dir().is_dir() {
        return;
    }
    let doc = parse_burrtools_file(bt_dir().join("Prisgon.xmpuzzle")).expect("parse Prisgon");
    let comment = doc.comment.as_deref().unwrap_or("");
    assert!(
        comment.contains("Götz"),
        "expected CP1252 'ö' decoded in Prisgon comment, got: {comment}"
    );
}

#[test]
fn imports_all_10_cube_examples_with_expected_reports() {
    if !bt_dir().is_dir() {
        return;
    }
    // 1. AlPackino: "Box" auto-detected as immovable Cage + 12 movable pieces + 1 solution with move tree
    {
        let doc = parse_burrtools_file(bt_dir().join("AlPackino.xmpuzzle")).unwrap();
        let (puz, rep) =
            import_burrtools_problem(&doc, &BurrToolsImportOptions::default_for_problem(&doc, 0))
                .unwrap();
        assert!(puz.has_cage());
        assert_eq!(puz.cage.count_nonzero(), 120);
        assert_eq!(puz.pieces.len(), 12);
        assert_eq!(puz.result.max, Int3D::new(6, 6, 5));
        assert_eq!(puz.solutions.len(), 1);
        assert!(puz.solutions[0].shifts.len() > 1);
        assert!(puz.info_popup);
        assert!(rep
            .adapted()
            .any(|n| n.feature.contains("Immovable Cage")));
        verify_solution_placements_reconstruct_grid(&puz, "AlPackino");

        // Roundtrip info_popup through export and re-import.
        let (rt_bytes, _) =
            export_burrtools_with_report(&puz, &BurrToolsExportOptions::default()).unwrap();
        let rt_doc = parse_burrtools_bytes(&rt_bytes).unwrap();
        assert!(rt_doc.comment_popup);
        let (rt_puz, _) =
            import_burrtools_problem(&rt_doc, &BurrToolsImportOptions::default_for_problem(&rt_doc, 0))
                .unwrap();
        assert!(rt_puz.info_popup);

        // Importing without cage extraction keeps "Box" weight=2 cleanly (no omission note).
        let (puz_nc, rep_nc) = import_burrtools_problem(
            &doc,
            &BurrToolsImportOptions {
                cage_slot: None,
                ..BurrToolsImportOptions::default()
            },
        )
        .unwrap();
        assert_eq!(puz_nc.piece_name(0), "Box");
        assert_eq!(puz_nc.piece_weight(0), 2);
        assert!(!rep_nc.omitted().any(|n| n.feature.contains("weight")));
        let (bytes_nc, _) =
            export_burrtools_with_report(&puz_nc, &BurrToolsExportOptions::default()).unwrap();
        let doc_nc = parse_burrtools_bytes(&bytes_nc).unwrap();
        let (reimp_nc, _) = import_burrtools_problem(
            &doc_nc,
            &BurrToolsImportOptions {
                cage_slot: None,
                ..BurrToolsImportOptions::default()
            },
        )
        .unwrap();
        assert_eq!(reimp_nc.piece_weight(0), 2);
    }

    // 2. BigMazeNCubes
    {
        let doc = parse_burrtools_file(bt_dir().join("BigMazeNCubes.xmpuzzle")).unwrap();
        let (puz, _) =
            import_burrtools_problem(&doc, &BurrToolsImportOptions::default_for_problem(&doc, 0))
                .unwrap();
        assert!(!puz.has_cage());
        assert_eq!(puz.pieces.len(), 3);
        assert_eq!(puz.result.max, Int3D::new(9, 9, 9));
        assert_eq!(puz.solutions.len(), 1);
        assert!(puz.solutions[0].shifts.len() > 1);
        verify_solution_placements_reconstruct_grid(&puz, "BigMazeNCubes");
    }

    // 3. Burr-Glar: "frame" auto-detected as immovable Cage + 12 movable pieces
    {
        let doc = parse_burrtools_file(bt_dir().join("Burr-Glar.xmpuzzle")).unwrap();
        let (puz, rep) =
            import_burrtools_problem(&doc, &BurrToolsImportOptions::default_for_problem(&doc, 0))
                .unwrap();
        assert!(puz.has_cage());
        assert_eq!(puz.cage.count_nonzero(), 104);
        assert_eq!(puz.pieces.len(), 12);
        assert_eq!(puz.result.max, Int3D::new(8, 8, 8));
        assert_eq!(puz.solutions.len(), 1);
        assert!(rep
            .adapted()
            .any(|n| n.feature.contains("Immovable Cage")));
        verify_solution_placements_reconstruct_grid(&puz, "Burr-Glar");
    }

    // 4. CubeInCage: disassembly groups imported cleanly (no omission note)
    {
        let doc = parse_burrtools_file(bt_dir().join("CubeInCage.xmpuzzle")).unwrap();
        let (puz, rep) =
            import_burrtools_problem(&doc, &BurrToolsImportOptions::default_for_problem(&doc, 0))
                .unwrap();
        assert_eq!(puz.pieces.len(), 6);
        assert_eq!(puz.piece_name(0), "Frame1");
        assert_eq!(puz.piece_name(1), "Frame2");
        assert_eq!(puz.piece_group(0), 1);
        assert_eq!(puz.piece_group(1), 1);
        assert_eq!(puz.piece_group(2), 1);
        assert_eq!(puz.piece_group(3), 0);
        assert_eq!(puz.result.max, Int3D::new(7, 7, 7));
        assert_eq!(puz.solutions.len(), 1);
        assert!(!rep.omitted().any(|n| n.feature.contains("group")));
        verify_solution_placements_reconstruct_grid(&puz, "CubeInCage");
    }

    // 5. DemoMirrorParadox: multi-problem + variable ranges
    {
        let doc = parse_burrtools_file(bt_dir().join("DemoMirrorParadox.xmpuzzle")).unwrap();
        assert_eq!(doc.problems.len(), 2);
        let (_, rep) =
            import_burrtools_problem(&doc, &BurrToolsImportOptions::default_for_problem(&doc, 0))
                .unwrap();
        assert!(rep
            .omitted()
            .any(|n| n.feature.contains("additional problem")));
        assert!(rep.omitted().any(|n| n.feature.contains("range")));
    }

    // 6. DemoPieceGenerator: variable ranges + mixed #/+
    {
        let doc = parse_burrtools_file(bt_dir().join("DemoPieceGenerator.xmpuzzle")).unwrap();
        let (puz, rep) =
            import_burrtools_problem(&doc, &BurrToolsImportOptions::default_for_problem(&doc, 0))
                .unwrap();
        assert!(puz.edge.count_nonzero() < puz.result.count_nonzero());
        assert!(rep.omitted().any(|n| n.feature.contains("range")));
    }

    // 7. Dereks_Dozen: multi-split separation tree (L41, 60 moves)
    {
        let doc = parse_burrtools_file(bt_dir().join("Dereks_Dozen.xmpuzzle")).unwrap();
        let (puz, _) =
            import_burrtools_problem(&doc, &BurrToolsImportOptions::default_for_problem(&doc, 0))
                .unwrap();
        assert_eq!(puz.pieces.len(), 12);
        assert_eq!(puz.solutions.len(), 1);
        assert_eq!(puz.solutions[0].shifts.len(), 61);
        let dl = disassembly_level(&puz.solutions[0]);
        assert_eq!(dl.first_separation, 41);
        assert_eq!(dl.total_moves, 60);
        verify_solution_placements_reconstruct_grid(&puz, "Dereks_Dozen");
    }

    // 8. DraculasDentalDesaster: color constraints imported cleanly (no omissions)
    {
        let doc = parse_burrtools_file(bt_dir().join("DraculasDentalDesaster.xmpuzzle")).unwrap();
        let (puz, rep) =
            import_burrtools_problem(&doc, &BurrToolsImportOptions::default_for_problem(&doc, 0))
                .unwrap();
        assert_eq!(puz.pieces.len(), 9);
        assert_eq!(puz.result.max, Int3D::new(14, 14, 14));
        assert_eq!(puz.solutions.len(), 1);
        assert_eq!(puz.color_palette.len(), 2);
        assert!(!rep.has_omissions(), "unexpected omissions: {:?}", rep.notes);
        verify_solution_placements_reconstruct_grid(&puz, "DraculasDentalDesaster");
    }

    // 9. PelikanBurr: "Cage" auto-detected as immovable Cage + 6 movable pieces
    {
        let doc = parse_burrtools_file(bt_dir().join("PelikanBurr.xmpuzzle")).unwrap();
        let (puz, rep) =
            import_burrtools_problem(&doc, &BurrToolsImportOptions::default_for_problem(&doc, 0))
                .unwrap();
        assert!(puz.has_cage());
        assert_eq!(puz.cage.count_nonzero(), 200);
        assert_eq!(puz.pieces.len(), 6);
        assert_eq!(puz.result.max, Int3D::new(8, 8, 8));
        assert_eq!(puz.solutions.len(), 1);
        assert_eq!(puz.solutions[0].shifts.len(), 109);
        assert!(puz.info_popup);
        assert!(rep
            .adapted()
            .any(|n| n.feature.contains("Immovable Cage")));
        verify_solution_placements_reconstruct_grid(&puz, "PelikanBurr");

        // Disabling cage import still imports all 7 pieces without a cage.
        let (puz_no_cage, _) = import_burrtools_problem(
            &doc,
            &BurrToolsImportOptions {
                cage_slot: None,
                ..BurrToolsImportOptions::default()
            },
        )
        .unwrap();
        assert!(!puz_no_cage.has_cage());
        assert_eq!(puz_no_cage.pieces.len(), 7);
    }

    // 10. SolidSixPieceBurrs: FromSolution range import + separationInfo preserved
    {
        let doc = parse_burrtools_file(bt_dir().join("SolidSixPieceBurrs.xmpuzzle")).unwrap();
        let opts = BurrToolsImportOptions::default_for_problem(&doc, 0);
        assert_eq!(opts.range_mode, RangeImportMode::FromSolution(0));
        let (puz, rep) = import_burrtools_problem(&doc, &opts).unwrap();
        assert_eq!(puz.pieces.len(), 6);
        assert_eq!(puz.result.max, Int3D::new(6, 6, 6));
        assert!(!puz.solutions.is_empty());
        assert!(puz.solutions[0].separation_info.is_some());
        assert!(rep.omitted().any(|n| n.feature.contains("range")));
        assert!(rep
            .adapted()
            .any(|n| n.feature.contains("Move-count-only")));
        verify_solution_placements_reconstruct_grid(&puz, "SolidSixPieceBurrs");

        // Export and re-import preserves <separationInfo> level summary.
        let expected_sep_info = puz.solutions[0].separation_info.clone();
        let (rt_bytes, _) =
            export_burrtools_with_report(&puz, &BurrToolsExportOptions::default()).unwrap();
        let rt_doc = parse_burrtools_bytes(&rt_bytes).unwrap();
        let (rt_puz, _) = import_burrtools_problem(
            &rt_doc,
            &BurrToolsImportOptions::default_for_problem(&rt_doc, 0),
        )
        .unwrap();
        assert_eq!(rt_puz.solutions[0].separation_info, expected_sep_info);
    }
}

#[test]
fn imported_cube_puzzles_pass_analyze_puzzle() {
    if !bt_dir().is_dir() {
        return;
    }
    for name in [
        "AlPackino.xmpuzzle",
        "BigMazeNCubes.xmpuzzle",
        "Burr-Glar.xmpuzzle",
        "CubeInCage.xmpuzzle",
        "Dereks_Dozen.xmpuzzle",
        "PelikanBurr.xmpuzzle",
        "SolidSixPieceBurrs.xmpuzzle",
    ] {
        let doc = parse_burrtools_file(bt_dir().join(name)).unwrap();
        let opts = BurrToolsImportOptions::default_for_problem(&doc, 0);
        let (puz, _) = import_burrtools_problem(&doc, &opts).unwrap();
        analyze_puzzle(&puz).unwrap_or_else(|e| panic!("analyze_puzzle failed on {name}: {e}"));
    }
}

#[test]
fn export_and_reimport_representative_puz_files() {
    for name in [
        "dnorty.puz",
        "Soma.puz",
        "Simple.puz",
        "checkerboard.puz",
        "1pbb.puz",
    ] {
        let orig = parse_puz_file(puz_dir().join(name)).unwrap();
        let (bytes, _rep) =
            export_burrtools_with_report(&orig, &BurrToolsExportOptions::default())
                .unwrap_or_else(|e| panic!("export {name}: {e}"));
        assert!(is_burrtools_bytes(&bytes));
        let doc = parse_burrtools_bytes(&bytes).unwrap();
        assert!(doc.was_compressed);
        let (reimp, _) =
            import_burrtools_problem(&doc, &BurrToolsImportOptions::default_for_problem(&doc, 0))
                .unwrap();

        assert_eq!(reimp.pieces.len(), orig.pieces.len(), "{name}: piece count");
        assert_eq!(reimp.result.max, orig.result.max, "{name}: result max");
        assert_eq!(
            reimp.result.count_nonzero(),
            orig.result.count_nonzero(),
            "{name}: result voxels"
        );
        assert_eq!(
            reimp.solutions.len(),
            orig.solutions.len(),
            "{name}: solution count"
        );
        verify_solution_placements_reconstruct_grid(&reimp, name);

        if let (Some(s_orig), Some(s_new)) = (orig.solutions.first(), reimp.solutions.first()) {
            let mut orig_clean = vec![s_orig.shifts[0].clone()];
            orig_clean.extend(s_orig.shifts.iter().skip(1).filter(|sh| !sh.pieces.is_empty()).cloned());
            if orig_clean.len() > 1 {
                assert_eq!(
                    disassembly_level(s_new),
                    puzzlesolver_core::disassembly_level_of_shifts(&orig_clean, s_orig.grid.max),
                    "{name}: disassembly level mismatch"
                );
                assert_eq!(
                    disassembly_stage_levels(&s_new.shifts, s_new.grid.max),
                    disassembly_stage_levels(&orig_clean, s_orig.grid.max),
                    "{name}: disassembly stage levels mismatch"
                );
            }
        }
    }
}

#[test]
fn export_uncompressed_xml_and_roundtrip_burrtools_files() {
    if !bt_dir().is_dir() {
        return;
    }
    for name in [
        "AlPackino.xmpuzzle",
        "BigMazeNCubes.xmpuzzle",
        "Dereks_Dozen.xmpuzzle",
        "PelikanBurr.xmpuzzle",
    ] {
        let doc1 = parse_burrtools_file(bt_dir().join(name)).unwrap();
        let (puz1, _) =
            import_burrtools_problem(&doc1, &BurrToolsImportOptions::default_for_problem(&doc1, 0))
                .unwrap();

        let opts = BurrToolsExportOptions {
            compress: false,
            ..BurrToolsExportOptions::default()
        };
        let (xml_bytes, _) = export_burrtools_with_report(&puz1, &opts).unwrap();
        assert!(is_burrtools_bytes(&xml_bytes));
        let doc2 = parse_burrtools_bytes(&xml_bytes).unwrap();
        assert!(!doc2.was_compressed);
        let (puz2, _) =
            import_burrtools_problem(&doc2, &BurrToolsImportOptions::default_for_problem(&doc2, 0))
                .unwrap();

        assert_eq!(puz2.pieces.len(), puz1.pieces.len(), "{name}: piece count");
        assert_eq!(puz2.has_cage(), puz1.has_cage(), "{name}: has_cage mismatch");
        assert_eq!(
            puz2.cage.count_nonzero(),
            puz1.cage.count_nonzero(),
            "{name}: cage voxel count mismatch"
        );
        assert_eq!(
            puz2.solutions.len(),
            puz1.solutions.len(),
            "{name}: solution count"
        );
        verify_solution_placements_reconstruct_grid(&puz2, name);
        assert_eq!(
            disassembly_level(&puz2.solutions[0]),
            disassembly_level(&puz1.solutions[0]),
            "{name}: level mismatch after roundtrip"
        );
    }
}

#[test]
fn cube_in_cage_solves_with_disassembly_groups() {
    if !bt_dir().is_dir() {
        return;
    }
    let doc = parse_burrtools_file(bt_dir().join("CubeInCage.xmpuzzle")).unwrap();
    let (puz, _) =
        import_burrtools_problem(&doc, &BurrToolsImportOptions::default_for_problem(&doc, 0))
            .unwrap();
    let report = puzzlesolver_core::solve_puzzle(&puz).expect("solve CubeInCage with groups");
    assert!(
        report.stats.solutions_assembled > 0,
        "expected CubeInCage assemblies > 0"
    );
    assert!(
        report.stats.solutions_disassembled >= 1,
        "expected CubeInCage to solve disassembly with group 1 frames, got {}",
        report.stats.solutions_disassembled
    );
    assert!(!report.solutions.is_empty());

    // Roundtrip export -> reimport preserves disassembly groups.
    let (bytes, _) =
        export_burrtools_with_report(&puz, &BurrToolsExportOptions::default()).unwrap();
    let doc2 = parse_burrtools_bytes(&bytes).unwrap();
    let (reimp, _) =
        import_burrtools_problem(&doc2, &BurrToolsImportOptions::default_for_problem(&doc2, 0))
            .unwrap();
    assert_eq!(reimp.piece_groups, puz.piece_groups);
}

#[test]
fn cube_in_cage_disassembly_reports_partial_interlocked_group() {
    if !bt_dir().is_dir() {
        return;
    }
    let doc = parse_burrtools_file(bt_dir().join("CubeInCage.xmpuzzle")).unwrap();
    let (mut puz, _) =
        import_burrtools_problem(&doc, &BurrToolsImportOptions::default_for_problem(&doc, 0))
            .unwrap();
    // Clear groups to verify partial-lock diagnostics when frames are treated as separate pieces.
    puz.piece_groups.clear();
    let report = puzzlesolver_core::solve_puzzle(&puz).expect("solve CubeInCage");
    assert!(
        report.stats.solutions_assembled > 0,
        "expected CubeInCage assemblies > 0"
    );
    assert_eq!(
        report.stats.solutions_disassembled, 0,
        "expected 0 fully disassembled solutions without group support"
    );
    let diag = report.stats.disasm_diag;
    assert!(
        diag.partially_locked > 0,
        "expected partially_locked > 0, got {diag:?}"
    );
    assert_eq!(
        diag.best_removed_count, 3,
        "expected 3 inner pieces removed before the 3 frame pieces lock, got {diag:?}"
    );
    assert_eq!(
        diag.best_locked_mask.count_ones(),
        3,
        "expected 3 locked frame pieces remaining, got {diag:?}"
    );
}

#[test]
fn high_dim_and_40_piece_burrtools_roundtrip() {
    let mut puz = puzzlesolver_core::Puzzle::new();
    for i in 0..40usize {
        let mut g = VoxelGrid::new(Int3D::new(1, 1, 1));
        g.set(0, 0, 0, (i + 1) as u8);
        puz.pieces.push(g);
    }
    let mut res = VoxelGrid::new(Int3D::new(28, 2, 1));
    for x in 0..28 {
        res.set(x, 0, 0, 1);
    }
    for x in 0..12 {
        res.set(x, 1, 0, 1);
    }
    puz.result = res;

    let (bytes, rep) =
        export_burrtools_with_report(&puz, &BurrToolsExportOptions::default()).unwrap();
    assert!(!rep.has_omissions());
    let doc = parse_burrtools_bytes(&bytes).unwrap();
    let (reimp, _) =
        import_burrtools_problem(&doc, &BurrToolsImportOptions::default_for_problem(&doc, 0))
            .unwrap();
    assert_eq!(reimp.pieces.len(), 40);
    assert_eq!(reimp.result.max, Int3D::new(28, 2, 1));
    analyze_puzzle(&reimp).expect("analyze_puzzle 28x2x1 40-piece puzzle");
}

#[test]
fn export_cage_and_omitted_features_report() {
    let mut puz = parse_puz_file(puz_dir().join("1pbb.puz")).unwrap();

    // Add a 1-voxel cage in a corner that doesn't collide with result?
    // Put it in an empty slot of result.max if available, or expand a synthetic puzzle.
    let mut cage_puz = puzzlesolver_core::Puzzle::new();
    let mut res = VoxelGrid::new(Int3D::new(3, 2, 1));
    for x in 0..3 {
        res.set(x, 0, 0, 1);
    }
    res.set(0, 1, 0, 1);
    cage_puz.result = res;

    let mut cage = VoxelGrid::new(Int3D::new(3, 2, 1));
    cage.set(0, 1, 0, 1);
    cage_puz.cage = cage;

    let mut piece = VoxelGrid::new(Int3D::new(3, 1, 1));
    piece.set(0, 0, 0, 1);
    piece.set(1, 0, 0, 1);
    piece.set(2, 0, 0, 1);
    cage_puz.pieces.push(piece);

    let (bytes, rep) =
        export_burrtools_with_report(&cage_puz, &BurrToolsExportOptions::default()).unwrap();
    assert!(rep
        .notes
        .iter()
        .any(|n| n.kind == CompatibilityKind::Adapted && n.feature.contains("Cage")));
    let doc = parse_burrtools_bytes(&bytes).unwrap();
    assert_eq!(doc.colors.len(), 2);
    assert_eq!(doc.problems[0].bitmap.len(), 2);
    assert!(doc.shapes.iter().any(|s| s.name.as_deref() == Some("Cage")));
    let (reimp, _) =
        import_burrtools_problem(&doc, &BurrToolsImportOptions::default_for_problem(&doc, 0))
            .unwrap();
    assert!(reimp.has_cage());
    assert_eq!(reimp.cage, cage_puz.cage);
    assert_eq!(reimp.pieces.len(), 1);

    // Test omitted feature reporting on export
    puz.placement_volumes.push(VoxelGrid::new(puz.result.max));
    puz.generated_solutions = puz.solutions.clone();
    puz.solve_log.push("log line".to_string());
    puz.options.allow_doubles = true;
    puz.options.disassemble = false;
    if let Some(sol) = puz.solutions.first_mut() {
        sol.uniqueness = Some(UniquenessReport {
            target_level: 1,
            disassemblable_count: 1,
            easier_count: 0,
            min_level: Some(1),
            exhaustive: true,
            is_unique_assembly: true,
            has_no_easier_solution: true,
        });
        sol.movie = Some(SavedMovieData {
            duration_ms: 1000,
            looping: false,
            speed_pct: 100,
            ..Default::default()
        });
        if let Some(sh) = sol.shifts.first_mut() {
            sh.camera = Some(SavedCameraPose::from_f32(0.5, 0.5, 10.0, [0.0, 0.0, 0.0]));
        }
    }

    let (_, omitted_rep) =
        export_burrtools_with_report(&puz, &BurrToolsExportOptions::default()).unwrap();
    for expected in [
        "placement volume",
        "generated candidate",
        "Solve engine log",
        "Allow doubles",
        "Disassemble disabled",
        "Uniqueness",
        "Movie timeline",
        "camera viewpoint",
    ] {
        assert!(
            omitted_rep
                .omitted()
                .any(|n| n.feature.contains(expected)),
            "missing omitted feature note containing '{expected}': {:?}",
            omitted_rep.notes
        );
    }
}
