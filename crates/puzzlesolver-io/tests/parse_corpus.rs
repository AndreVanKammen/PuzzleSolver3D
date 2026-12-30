use std::fs;
use std::path::PathBuf;

use puzzlesolver_io::{parse_puz_file, parse_puz_str, serialize_puz};

fn test_data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("test-data")
}

#[test]
fn parses_all_puz_files_without_error() {
    let dir = test_data_dir();
    let collect_puz = |d: &std::path::Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = fs::read_dir(d)
            .unwrap_or_else(|e| panic!("read {} directory: {e}", d.display()))
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("puz"))
            })
            .collect();
        v.sort();
        v
    };

    let mut paths = collect_puz(&dir);
    assert!(
        paths.len() >= 10,
        "expected at least 10 .puz files in test-data/, found {}",
        paths.len()
    );

    let local_dir = dir.join("local");
    if local_dir.is_dir() {
        paths.extend(collect_puz(&local_dir));
    }

    let mut errors = Vec::new();
    for path in &paths {
        if let Err(err) = parse_puz_file(path) {
            errors.push(format!("{}: {err}", path.display()));
        }
    }

    assert!(
        errors.is_empty(),
        "failed to parse {} .puz files:\n{}",
        errors.len(),
        errors.join("\n")
    );
}

#[test]
fn roundtrip_representative_files() {
    let dir = test_data_dir();
    for name in [
        "1pbb.puz",
        "checkerboard.puz",
        "dnorty.puz",
        "Soma.puz",
        "Simple.puz",
        "Pentacube Frame on Board.puz",
        "12 stukje van 5 kubbesen 3x4x5.puz",
    ] {
        let path = dir.join(name);
        let original = parse_puz_file(&path).unwrap_or_else(|e| panic!("parse {name}: {e}"));
        let serialized = serialize_puz(&original);
        assert!(serialized.contains("\r\n"), "{name} must serialize with CRLF");
        let reparsed = parse_puz_str(&serialized).unwrap_or_else(|e| panic!("reparse {name}: {e}"));

        assert_eq!(reparsed.pieces, original.pieces, "{name}: pieces mismatch");
        assert_eq!(reparsed.result, original.result, "{name}: result mismatch");
        assert_eq!(reparsed.edge_edited, original.edge_edited, "{name}: edge_edited mismatch");
        if original.edge_edited {
            assert_eq!(reparsed.edge, original.edge, "{name}: edge mismatch");
        }
        assert_eq!(reparsed.options, original.options, "{name}: options mismatch");
        assert_eq!(reparsed.info, original.info, "{name}: info mismatch");
        assert_eq!(reparsed.solutions.len(), original.solutions.len(), "{name}: solution count mismatch");
        assert_eq!(reparsed.solve_log, original.solve_log, "{name}: solve_log mismatch");
        assert_eq!(reparsed.stats.solutions_assembled, original.stats.solutions_assembled, "{name}: assembled stats mismatch");
        assert_eq!(reparsed.stats.solutions_disassembled, original.stats.solutions_disassembled, "{name}: disassembled stats mismatch");
    }
}

#[test]
fn cp1252_nbsp_in_solvelog_preserved() {
    let dir = test_data_dir();
    let cb = parse_puz_file(dir.join("checkerboard.puz")).expect("parse checkerboard.puz");
    assert!(
        cb.solve_log.iter().any(|l| l.contains("25\u{00A0}780")),
        "expected CP1252 NBSP in checkerboard.puz solve log"
    );

    let dn = parse_puz_file(dir.join("dnorty.puz")).expect("parse dnorty.puz");
    assert!(
        dn.solve_log.iter().any(|l| l.contains("1\u{00A0}712")),
        "expected CP1252 NBSP in dnorty.puz solve log"
    );
}

#[test]
fn legacy_dutch_keywords_and_29_piece_puzzle() {
    let dir = test_data_dir();
    let dutch = parse_puz_file(dir.join("888822C.PUZ")).expect("parse 888822C.PUZ");
    assert_eq!(dutch.pieces.len(), 17);

    let penta = parse_puz_file(dir.join("Pentacube Frame on Board.puz")).expect("parse 29-piece puzzle");
    assert_eq!(penta.pieces.len(), 29);
    assert_eq!(penta.pieces[28].get(0, 0, 0), 29);
}
