pub struct SamplePuzzle {
    pub name: &'static str,
    pub filename: &'static str,
    pub bytes: &'static [u8],
}

pub const SAMPLE_PUZZLES: &[SamplePuzzle] = &[
    SamplePuzzle {
        name: "Simple (2 pieces, 2×2×2)",
        filename: "Simple.puz",
        bytes: include_bytes!("../../../test-data/Simple.puz"),
    },
    SamplePuzzle {
        name: "1pbb (2 pieces, 7×7×7 box)",
        filename: "1pbb.puz",
        bytes: include_bytes!("../../../test-data/1pbb.puz"),
    },
    SamplePuzzle {
        name: "Dnorty (6 pieces, 8×8×8 burr)",
        filename: "dnorty.puz",
        bytes: include_bytes!("../../../test-data/dnorty.puz"),
    },
    SamplePuzzle {
        name: "Checkerboard (9 pieces, 21×21×3)",
        filename: "checkerboard.puz",
        bytes: include_bytes!("../../../test-data/checkerboard.puz"),
    },
    SamplePuzzle {
        name: "Soma Cube (7 pieces, 3×3×3)",
        filename: "Soma.puz",
        bytes: include_bytes!("../../../test-data/Soma.puz"),
    },
];

pub struct WoodTextureAsset {
    pub name: &'static str,
    pub png_bytes: &'static [u8],
}

/// Representative 128×128 wood grain textures extracted from `Puzz3DViewFrame.dfm`.
pub const WOOD_TEXTURES: &[WoodTextureAsset] = &[
    WoodTextureAsset {
        name: "Golden Oak",
        png_bytes: include_bytes!("../assets/textures/texture_00.png"),
    },
    WoodTextureAsset {
        name: "Mahogany",
        png_bytes: include_bytes!("../assets/textures/texture_02.png"),
    },
    WoodTextureAsset {
        name: "Walnut",
        png_bytes: include_bytes!("../assets/textures/texture_03.png"),
    },
    WoodTextureAsset {
        name: "Cherry",
        png_bytes: include_bytes!("../assets/textures/texture_07.png"),
    },
    WoodTextureAsset {
        name: "Maple",
        png_bytes: include_bytes!("../assets/textures/texture_08.png"),
    },
    WoodTextureAsset {
        name: "Cedar",
        png_bytes: include_bytes!("../assets/textures/texture_10.png"),
    },
    WoodTextureAsset {
        name: "Pine",
        png_bytes: include_bytes!("../assets/textures/texture_11.png"),
    },
];
