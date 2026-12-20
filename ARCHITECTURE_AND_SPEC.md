# PuzzleSolver 3D — Architecture & Specification

> Reverse-engineered from the original **Delphi 5** codebase (v0.97, © 2000 KMN software / A. van Kammen) and validated against all **202** `.puz` files in [`test-data/`](file:///home/andre/dev/Personal/PuzzleSolver3D/test-data/).
> **No legacy files were modified during this audit.**

---

## 1. Repository Inventory, File Encodings & DFM Formats

The repository contains **42** Delphi source/form files (no `.inc` files exist):

- **3** project files (`.dpr`): [`PuzzleSolver3D.DPR`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzleSolver3D.DPR) (main GUI app), [`PS3DKeyGen.dpr`](file:///home/andre/dev/Personal/PuzzleSolver3D/PS3DKeyGen.dpr) (CLI keygen), [`PuzzKeyGen.dpr`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzKeyGen.dpr) (GUI keygen)
- **26** Pascal units (`.pas` / `.PAS`) — including third-party headers ([`Alg/AKOpenGL.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/Alg/AKOpenGL.pas), [`Alg/Geometry.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/Alg/Geometry.pas)) and an older Turbo Pascal / DOS reference unit ([`test-data/DPTEKPUZ.PAS`](file:///home/andre/dev/Personal/PuzzleSolver3D/test-data/DPTEKPUZ.PAS))
- **12** form/frame definitions (`.dfm`)
- **0** include files (`.inc`)

### 1.1 Binary `.dfm` Files (4 of 12)

Delphi 5 binary DFM format begins with the 3-byte resource prefix `FF 0A 00` followed by a standard `TPF0` component stream (embedding bitmaps/textures/image lists). Any modern converter/tooling must use Delphi's `convert.exe -t` or a `TPF0` parser on these four files:

| File | Size | Root Class | Notes |
| --- | ---: | --- | --- |
| [`Puzz3DViewFrame.dfm`](file:///home/andre/dev/Personal/PuzzleSolver3D/Puzz3DViewFrame.dfm) | 1,597,747 B | `TPuzzel3DViewFrame` | Embeds `ImageList1` wood/material textures (128×128) |
| [`PuzzMain.dfm`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzMain.dfm) | 1,128,763 B | `TPuzSolveForm` | Embeds toolbar/logo `TImageList`s + nested frame instances |
| [`PuzzPrefferencesForm.dfm`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzPrefferencesForm.dfm) | 14,245 B | `TPreferencesForm` | Preferences dialog (mostly unimplemented stub) |
| [`PuzzAboutForm.dfm`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzAboutForm.dfm) | 7,559 B | `TAboutBox` | About / Registration modal |

The remaining **8** `.dfm` files are plain **ASCII text**:
[`Alg/AKColors.dfm`](file:///home/andre/dev/Personal/PuzzleSolver3D/Alg/AKColors.dfm),
[`PuzzEditFrame.dfm`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzEditFrame.dfm),
[`PuzzKeyGenU.dfm`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzKeyGenU.dfm),
[`PuzzPiecesFrame.dfm`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzPiecesFrame.dfm),
[`PuzzPlayFrame.dfm`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzPlayFrame.dfm),
[`PuzzResultFrame.dfm`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzResultFrame.dfm),
[`PuzzSolveFrame.dfm`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolveFrame.dfm),
[`PuzzSplash.dfm`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSplash.dfm).

### 1.2 Windows-1252 / Non-ASCII Source & Data Files

All `.dpr` and `.pas` files are pure ASCII **except two** Windows-1252 (Latin-1 compatible; no bytes in `0x80..0x9F`) `.pas` files:

| File | Line | Byte(s) | Decoded Content |
| --- | ---: | --- | --- |
| [`PuzzSolverUnit.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas) | 230 | `0xE9` (×2) | Comment: `{Info voor het in de puzzel zetten van één stukje)}` |
| [`PuzzAboutForm.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzAboutForm.pas) | 75 | `0xA9` (×1) | String literal: `'© Copyright 2000'#13+` |

In [`test-data/`](file:///home/andre/dev/Personal/PuzzleSolver3D/test-data/) (202 `.puz`, 78 `.~puz` backups, 1 `.zip`, 1 `.pas`):
- All **202** `.puz` files use **CRLF** (`\r\n`) line endings.
- **2** `.puz` files contain non-ASCII byte `0xA0` (Windows-1252 non-breaking space) **solely inside `SOLVELOG` lines**, written by Delphi's locale-dependent `Format('%.0n', ...)` thousand separator:
  - [`test-data/checkerboard.puz`](file:///home/andre/dev/Personal/PuzzleSolver3D/test-data/checkerboard.puz) line 590: `Memory used for bit compare 25\xa0780`
  - [`test-data/dnorty.puz`](file:///home/andre/dev/Personal/PuzzleSolver3D/test-data/dnorty.puz) line 171: `Memory used for bit compare 1\xa0712`

> **Porting note:** Decode legacy `.pas` and `.puz` inputs with Windows-1252 (fallback from UTF-8) rather than strict UTF-8.

---

## 2. Exact Architecture Overview

```text
PuzzleSolver3D.DPR
 ├── PuzzDef.pas               Constants, types, registry config, license hash
 ├── Alg/AKTypes.pas           TInt3D, TObject3DRecord, DoRot (24 orientations), trim, flood-fill
 ├── Alg/AKColors.pas          256-entry ColorTable & shading helper ChangeColor
 ├── Alg/AKVarLink.pas         Bidirectional observer bindings (thread-marshaled via 100ms TTimer)
 ├── Alg/AkStrings.pas         TCommandLineParser (tokenizer for .puz lines) & string helpers
 ├── Alg/SortList.pas          Linked-list insertion sort (used for painter's algo Z-sorting)
 ├── Alg/Unt3D.pas             Legacy integer 3×3 rotation matrix (scaled by 30000) & perspective
 ├── Alg/AKGraphics.pas        GetAKAngle (fast octant pseudo-angle) & 2D point add/sub
 ├── Alg/AKEditRaster.pas      TEditRaster custom 2D slice editor component
 ├── Alg/AKOpenGL.pas          OpenGL 1.1 dynamic header (Mike Lischke)
 ├── Alg/Geometry.pas          Vector/quaternion math (Mike Lischke, contains asm)
 ├── Alg/AnimatedImageList.pas Hover-animated TPaintBox logo component
 ├── PuzzleSolutionsClass.pas  TPuzzleSolution & TPuzzleSolutions (dedup, shift->pos, sort)
 ├── PuzzSolverUnit.pas        TPuzzle (file I/O), TRotationOffsets, TPuzzleSolver (TThread + x86 asm)
 ├── Puzz3DThread.pas          T3DPuzzelDraw (background GDI + experimental OpenGL render thread)
 └── UI Forms / Frames
      ├── PuzzMain.PAS         TPuzSolveForm (host window, menus, toolbar, demo ticker, mode switching)
      ├── PuzzPiecesFrame.pas  Piece list & New/Copy/Delete controls
      ├── PuzzResultFrame.pas  Result ("What may be filled") vs Edge ("What must be filled") toggle
      ├── PuzzEditFrame.pas    Wraps TEditRaster + Z-slice trackbar + Size/Tools/Transform tabs
      ├── PuzzSolveFrame.pas   Analyze / Solving (Progress, Tracking, Statistics) / Solutions tabs
      ├── PuzzPlayFrame.pas    Experimental manual Assembling / Disassembling playground
      ├── Puzz3DViewFrame.pas  3D viewport wrapper + camera/render controls + texture popup
      ├── PuzzAboutForm.pas    About box + registration dialog
      ├── PuzzSplash.pas       Startup splash screen (5s timer / click-to-close)
      └── PuzzPrefferencesForm.pas  Unwired Preferences dialog stub
```

### Key Global Limits ([`PuzzDef.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzDef.pas#L12-L31))

| Constant | Value | Meaning |
| --- | ---: | --- |
| `SolveEngineVersion` | `3` | Incompatible resume states reset on mismatch |
| `MaxStukjes` | `32` | Max pieces per puzzle (bitmask uses `NrOfPieceSetCardinals = (32+32) div 32 = 2` DWORDs; max observed in `test-data/`: **29**) |
| `PuzzelMaxX/Y/Z` | `24` | Max grid dimensions along each axis (max observed: `24×24×24`) |
| `PuzzelMaxDataSize` | `13,824` | `24 × 24 × 24` (fits in signed 16-bit `SmallInt`, max `32,767`) |
| `MaxMogOffsets` | `2,000` | Max placements stored per unique piece (max observed: `800`) |
| `MaxMovesPerPiece` | `10,000` | Max BFS states per piece-removal wave (`PrevMoves` / `MoveCache1` / `MoveCache2`) |
| `MaxOplStappen` | `100` | Unused legacy constant for single-piece disassembly |
| `MaxOplStappenTotaal` | `250` | Max total steps in a saved disassembly (`OplPos`) (max observed: `76`) |
| `OutOfPuzPos` | `41` | Coordinate sentinel (`±41`) indicating a removed piece |
| `VersionNumber` | `'0.97'` | Reported in About dialog |

### Windows Registry Keys ([`PuzzDef.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzDef.pas#L155-L202))
- `HKLM\Software\KMN\PuzzleSolver3D`: `LicenceName`, `LicenceKey`
- `HKCU\Software\PuzzleSolver3D`: `FormLeft`, `FormTop`, `FormWidth`, `FormHeight`, `EditWidth`, `LastFile`, `FullScreen`

### License Verification ([`PuzzDef.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzDef.pas#L123-L153))
`ValidKey(Name, Key)` requires `length(Name) >= 4` and `length(Key) == 8`, strips spaces and uppercases `Name`, computes an iterative 32-bit wrapping hash over 123 iterations, scales negative results by `-3`, repeatedly divides by `19` while `> 5000`, and checks `(value div 5) == 75` (i.e. `375..379`). Keygens [`PS3DKeyGen.dpr`](file:///home/andre/dev/Personal/PuzzleSolver3D/PS3DKeyGen.dpr) and [`PuzzKeyGenU.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzKeyGenU.pas) randomly sample 8-char strings from `ABCDEFGHJKLMNPQRSTUVWXYZ23456789` until `value == 376`. Demo mode disables **Save / Save As** and displays a scrolling banner.

---

## 3. Exact Puzzle File Format (`.puz`)

The `.puz` format is a **line-oriented, CRLF-terminated ASCII (Windows-1252 in logs) text format** parsed by [`TPuzzle.LeesPuzzelIn`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L379-L654) and written by [`TPuzzle.SavePuzzel`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L705-L835).
**There is no fixed magic header.** The parser loops until EOF, splitting each directive line on `,` and `' '` (`TCommandLineParser.Create(S, [',',' '])`) and matching `ParamStr[1]` **case-insensitively**.

When overwriting a file, `SavePuzzel` renames the existing file to `<name>.~puz` as a backup.

### 3.1 Voxel Block Encoding (`ReadObject` / `SaveStukToFile`)

Every 3D object (`PIECE`, `RESULT`, `EDGE`, `SOLUTION`) has header dimensions `MaxX,MaxY,MaxZ` followed by exactly **`MaxY` lines** (iterating `Y = 0 .. MaxY - 1`).
Each line contains **`MaxZ` comma-separated strings** (for `Z = 0 .. MaxZ - 1`).
Each string has up to **`MaxX` characters** (for `X = 0 .. MaxX - 1`).

```text
<KEYWORD> <MaxX>,<MaxY>,<MaxZ>[,<ExtraParams...>]
<row Y=0: slice Z=0 (MaxX chars)>,<slice Z=1>,...,<slice Z=MaxZ-1>
<row Y=1: ...>
...
<row Y=MaxY-1: ...>
```

**Character-to-value mapping** ([`PuzzSolverUnit.pas:415-425`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L415-L425), [`686-696`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L686-L696)):

| Character | Value | Meaning |
| --- | ---: | --- |
| `' '` (or any other char) | `0` | Empty voxel (`SaveStukToFile` also writes `' '` for `0` and `255`) |
| `'A'..'Z'` (case-insensitive on read) | `1..26` | Piece / color index `ord(upper(ch)) - ord('A') + 1` |
| `'0'..'9'` | `27..36` | Piece / color index `ord(ch) - ord('0') + 27` (used for pieces 27–32; e.g., [`Pentacube Frame on Board.puz`](file:///home/andre/dev/Personal/PuzzleSolver3D/test-data/Pentacube%20Frame%20on%20Board.puz) has 29 pieces ending with `'0'`, `'1'`, `'2'`) |

> **Forced color on read:**
> - `PIECE` / `STUK`: any non-zero voxel is forced to `PieceCount` (1-based piece number).
> - `RESULT` / `OPLOSSING`: any non-zero voxel is forced to `1`.
> - `EDGE`: any non-zero voxel is forced to `2` (and sets `EdgeObjEdited := true`).
> - `SOLUTION`: preserves per-voxel piece indices (`pColor = 0`).

### 3.2 Complete Directive Reference

All keywords observed across all **202** `.puz` files in `test-data/` (0 unknown lines across the entire corpus):

| Directive | Legacy Alias | Count in `test-data/` | Syntax & Payload |
| --- | --- | ---: | --- |
| `PIECE` | `STUK` | 1,742 / 98 | `PIECE X,Y,Z` + `Y` voxel rows. Increments `PieceCount`. |
| `RESULT` | `OPLOSSING` | 181 / 10 | `RESULT X,Y,Z` + `Y` voxel rows. Target volume ("what may be filled"). |
| `EDGE` | — | 18 | `EDGE X,Y,Z` + `Y` voxel rows. Mandatory-fill shell ("what must be filled"). If absent, auto-generated from `RESULT` surface voxels. |
| `INFORMATION` | — | 2 | `INFORMATION N` + `N` free-text lines stored in `PuzzleInfo`. |
| `OPTIONS` | — | 128 | `OPTIONS OmtrekGesloten,Disassemble,SaveSolutions,AllowDoubles` (each `0` or `1`). Default `1,1,1,0`. **Note:** `ScanForPlacement` is neither saved nor loaded. |
| `PIECEPLACEMENTS` | — | 757 | `PIECEPLACEMENTS PieceNr,Count` + `Count` lines of `Offset,Rotation`. Precomputed valid placements (up to `MaxMogOffsets = 2000`) for unique piece index `PieceNr` (1-based). |
| `ENGINEVERSION` | — | 113 | `ENGINEVERSION V` (observed: `1`: 24 files, `2`: 54 files, `3`: 35 files). Current code expects `3`. |
| `ANALYZED` | — | 1 | `ANALYZED`. Sets `SolveAnalyzed = true`. |
| `ABORTED` | — | 28 | `ABORTED,p1,p2,...,pN`. Resume indices for `PuzzleStats.RecurseProgress[1..N]`. Reset if `ENGINEVERSION <> 3`. |
| `FINISHED` | — | 124 | `FINISHED`. Sets `SolveAnalyzed = SolveStart = SolveFinished = true`. |
| `STATS` | — | 113 | `STATS OplUitElkaar,OplInElkaar,TotalPieceChecked,TotalPieceBackTrack,TotalPieceFit,Progress,MSecsLeft,MSecsEllapsed` (`Int64`). Note: `TotalPieceMoved` and `TotalPuzzleMoveCheck` are **not** persisted. |
| `SOLUTION` | — | 260,794 | `SOLUTION X,Y,Z,OplCount[,Rot1,Off1,...,RotK,OffK]` + `Y` voxel rows (`SolObj`) + `OplCount` shift lines. |
| `SOLVELOG` | — | 124 | `SOLVELOG N` + `N` timestamped log lines stored in `PuzzleLog`. May contain `0xA0` NBSP from Delphi locale formatting. |

#### `SOLUTION` Details
- **Header extra params**:
  - `OplCount` = number of relative shift lines following the `Y` voxel rows.
  - Optional `(Rotation, Offset)` pairs for pieces `1..PieceCount`:
    - Observed in `test-data/`: **235,834** headers with pairs, **24,960** legacy headers without pairs (`len(parts) == 5`).
    - When absent or when `Rot1 == 255` (sentinel, e.g., [`De van der Poel-puzzel desgin W v.d.puz`](file:///home/andre/dev/Personal/PuzzleSolver3D/test-data/De%20van%20der%20Poel-puzzel%20desgin%20W%20v.d.puz)), `TmpOplPos[1].Rotation = 255` marks placement metadata as unavailable (disables disassembly re-checking and piece orientation preview in Play/Solutions).
- **Shift lines** (`OplCount` lines):
  ```text
  dX,dY,dZ,Count[,PieceIdx1,PieceIdx2,...,PieceIdxCount]
  ```
  - Step 1 is always `0,0,0,0` (initial assembled state).
  - Step `t >= 2` adds `(dX, dY, dZ)` to the cumulative position of each listed 1-based piece index (`MakePosFromShifts`, [`PuzzleSolutionsClass.pas:229-243`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzleSolutionsClass.pas#L229-L243)).
  - Removal of a piece/sub-assembly is encoded by a large displacement (`abs(dX) > 30` or `abs(dY) > 30` or `abs(dZ) > 30`), which `GetOplInfoStr` uses to delimit shift-level strings (e.g., `"4-2-1"`).

### 3.3 Canonical Example (`test-data/1pbb.puz`, abbreviated)

```text
PIECE 7,7,7
AAAAAAA,AAAAAAA,AAAAAAA,AAAAAAA,AAAAAAA,AAAAAAA,AAAAAAA
... (7 rows total)
PIECE 3,3,7
BBB,   ,   ,   ,   ,   ,BBB
BBB, BB, B , B , B , B ,BBB
BBB,  B,   ,   ,   ,   ,BBB
RESULT 7,7,7
... (7 rows total)
EDGE 7,7,7
... (7 rows total)
OPTIONS 0,1,1,0
PIECEPLACEMENTS 1,24
0,0
... (24 lines)
PIECEPLACEMENTS 2,24
16,0
... (24 lines)
ENGINEVERSION 3
FINISHED
STATS 1,8,49,0,9,0,0,0
SOLUTION 7,7,7,18,0,0,0,16
... (7 rows of assembled piece indices A/B)
0,0,0,0
0,0,1,1,1
... (18 shift lines total, ending with: 0,0,36,1,1)
SOLVELOG 16
21:27:51.540 ******************************Analyzing************************
... (16 lines)
```

---

## 4. 3D Coordinate System, 24-Orientation Rotations & Pruning

### 4.1 Voxel Storage & Linear Indexing ([`Alg/AKTypes.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/Alg/AKTypes.pas#L6-L17))

```pascal
TInt3DField = SmallInt; // signed 16-bit
TInt3D = packed record X, Y, Z, Filler: TInt3DField; end; // 8 bytes
TObject3DRecord = record Max: TInt3D; Data: PByteArr; end;
```

- Coordinates are **0-based** internally (`0 <= X < Max.X`, `0 <= Y < Max.Y`, `0 <= Z < Max.Z`).
- `TEditRaster` uses **1-based** UI coordinates and subtracts 1 before indexing.
- **Row-major X-fastest layout** (`GetDataPos`, [`AKTypes.pas:279-282`](file:///home/andre/dev/Personal/PuzzleSolver3D/Alg/AKTypes.pas#L279-L282)):
  $$\text{offset}(X, Y, Z) = M_X \cdot (M_Y \cdot Z + Y) + X$$
- Inverse (`GetXYZFromDataPos`, [`AKTypes.pas:284-293`](file:///home/andre/dev/Personal/PuzzleSolver3D/Alg/AKTypes.pas#L284-L293)):
  $$X = \text{off} \bmod M_X, \quad Y = \lfloor \text{off} / M_X \rfloor \bmod M_Y, \quad Z = \lfloor \text{off} / (M_X M_Y) \rfloor$$
- `GetDataSize(M) = M.X * M.Y * M.Z` (`Word`, max `13,824` for `24³`).
- In the 3D renderer ([`Puzz3DThread.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/Puzz3DThread.pas#L928-L935)), OpenGL negates `Y` and `Z` after applying the software rotation matrix to reconcile the Y-down/Z-into-screen convention with OpenGL's Y-up/Z-out-of-screen axes.

### 4.2 The 24 Proper Rotations (`DoRot`, [`Alg/AKTypes.pas:314-364`](file:///home/andre/dev/Personal/PuzzleSolver3D/Alg/AKTypes.pas#L314-L364))

`DoRot(R, I, O, M)` maps `R ∈ 0..23` to all **24 distinct proper rotations** of the octahedral group $O$ ($\det = +1$). It composes three in-plane 90° rotations `Rot(k, a, b, ao, bo, am, bm)`:
1. `k = 1`: `(a, b) -> (a, b)`
2. `k = 2`: `(a, b) -> (bm-1-b, a)`, swap `(am, bm)`
3. `k = 3`: `(a, b) -> (am-1-a, bm-1-b)`
4. `k = 4`: `(a, b) -> (b, am-1-a)`, swap `(am, bm)`

To skip redundant states, `if R > 19 then inc(R, 4)` maps `20..23` to `raw = 24..27`, then extracts base-4 digits `rz = raw mod 4` (XY plane), `ry = (raw div 4) mod 4` (YZ plane), `rx = (raw div 16) mod 4` (ZX plane).

Verified table (all 24 matrices unique, all $\det = +1$; each negative coordinate `-c` is shifted by `M'_axis - 1` to stay in `[0, M'_axis - 1]`):

| `R` | `raw` (`z,y,x`) | Output Dimensions `M'` | Linear Map `(x', y', z')` |
| ---: | :---: | :---: | --- |
| 0 | 0 (`0,0,0`) | `(Mx, My, Mz)` | `( x,  y,  z)` |
| 1 | 1 (`1,0,0`) | `(My, Mx, Mz)` | `(-y,  x,  z)` |
| 2 | 2 (`2,0,0`) | `(Mx, My, Mz)` | `(-x, -y,  z)` |
| 3 | 3 (`3,0,0`) | `(My, Mx, Mz)` | `( y, -x,  z)` |
| 4 | 4 (`0,1,0`) | `(Mx, Mz, My)` | `( x, -z,  y)` |
| 5 | 5 (`1,1,0`) | `(My, Mz, Mx)` | `(-y, -z,  x)` |
| 6 | 6 (`2,1,0`) | `(Mx, Mz, My)` | `(-x, -z, -y)` |
| 7 | 7 (`3,1,0`) | `(My, Mz, Mx)` | `( y, -z, -x)` |
| 8 | 8 (`0,2,0`) | `(Mx, My, Mz)` | `( x, -y, -z)` |
| 9 | 9 (`1,2,0`) | `(My, Mx, Mz)` | `(-y, -x, -z)` |
| 10 | 10 (`2,2,0`) | `(Mx, My, Mz)` | `(-x,  y, -z)` |
| 11 | 11 (`3,2,0`) | `(My, Mx, Mz)` | `( y,  x, -z)` |
| 12 | 12 (`0,3,0`) | `(Mx, Mz, My)` | `( x,  z, -y)` |
| 13 | 13 (`1,3,0`) | `(My, Mz, Mx)` | `(-y,  z, -x)` |
| 14 | 14 (`2,3,0`) | `(Mx, Mz, My)` | `(-x,  z,  y)` |
| 15 | 15 (`3,3,0`) | `(My, Mz, Mx)` | `( y,  z,  x)` |
| 16 | 16 (`0,0,1`) | `(Mz, My, Mx)` | `( z,  y, -x)` |
| 17 | 17 (`1,0,1`) | `(Mz, Mx, My)` | `( z,  x,  y)` |
| 18 | 18 (`2,0,1`) | `(Mz, My, Mx)` | `( z, -y,  x)` |
| 19 | 19 (`3,0,1`) | `(Mz, Mx, My)` | `( z, -x, -y)` |
| 20 | 24 (`0,2,1`) | `(Mz, My, Mx)` | `(-z, -y, -x)` |
| 21 | 25 (`1,2,1`) | `(Mz, Mx, My)` | `(-z, -x,  y)` |
| 22 | 26 (`2,2,1`) | `(Mz, My, Mx)` | `(-z,  y,  x)` |
| 23 | 27 (`3,2,1`) | `(Mz, Mx, My)` | `(-z,  x, -y)` |

Editor transform button mappings ([`PuzzEditFrame.pas:147-156`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzEditFrame.pas#L147-L156)):
- Rotate X Up/Down: `R = 12` / `R = 4`
- Rotate Y Left/Right: `R = 16` / `R = 22`
- Rotate Z Left/Right: `R = 3` / `R = 1`
- Mirror X/Y/Z: `taMirror` axis `0` / `1` / `2` (`AxisMax - c - 1`)

### 4.3 Symmetry & Duplicate Pruning

There are **five** distinct symmetry/duplicate pruning mechanisms:

1. **Identical-Piece Grouping (`ScanPuzzelStukjes`, [`PuzzSolverUnit.pas:1575-1600`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L1575-L1600))**:
   - Compares piece `CurSt`'s `Rotations[0]` offset list against every prior piece `StTel < CurSt` across all 24 rotations (`CheckEqual`: exact `OffsetCount` + `CompareMem` on sorted destination-stride linear offsets).
   - **Important detail:** `TRotationOffsets.Create` clips rotated voxels against `OplossingObj.Max`, so comparing offset lists is only guaranteed exact for pieces that fit inside `ResultObj.Max`. (An old note in `PuzzMain.PAS:1023` references a past bug around this.)
   - Duplicates share `StukIndex := StTel`, increment `StukInfo[StTel].PieceCount`, and share `Rotations` and `PlacementInfo`.

2. **Piece Self-Symmetry Deduplication ([`PuzzSolverUnit.pas:1602-1612`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L1602-L1612))**:
   - For each unique piece, `rot = 1..23` is compared via `CheckEqual` against earlier rotations `0..rot-1`. Identical rotations are freed and left `nil`.

3. **Placement Reachability & Edge Pruning (`ControleerVulling`, [`PuzzSolverUnit.pas:1457-1521`, `1692-1732`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L1457-L1521))**:
   - For each candidate placement of piece `CurSt`, temporarily places it into `OplossingObj`, then greedily stamps every remaining valid placement of all other pieces using sentinel value `123` (`PasEnPlaatsInOplossing` treats `0` and `123` as open).
   - Rejects the candidate placement (marks `Rotation := 255` and compacts array) if:
     - any other piece has zero fitting placements left, OR
     - `Options.OmtrekGesloten` is true and any `EdgeObj` voxel remains `0`, OR
     - remaining empty voxels exceed `EmptyRoomInPuzzle = OplBlokCount - StukTotalBlokCount`.

4. **Target-Volume Rotational Symmetry Breaking (`ScanSymetryAndSortPieces`, [`PuzzSolverUnit.pas:1323-1455`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L1323-L1455))**:
   - Computes all 24 `TRotationOffsets` of `SymetryObj` (copy of `OplossingObj`).
   - Marks `RotatieOplossingSym[rot] = true` whenever `rot > 0` equals any earlier rotation `0..rot-1` (always keeps `rot = 0` as `false`).
   - Picks the **last** sorted unique piece (`PieceCount == 1`, i.e., the one with the most placements) and deletes all of its placements whose `Rotation` has `RotatieOplossingSym[rot] == true`.
   - Note: only one piece's symmetry rotations are removed, and only if `PieceCount == 1` (unique piece).
   - Sorts `SortPieces` by bubble sort: ascending `PlacementCount`, then descending `BlockCount` (note: [`PuzzSolverUnit.pas:1399`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L1399) actually swaps when `N1 < N2`, so larger `BlockCount` goes first), then descending `StukIndex`, then descending `PieceCount`.

5. **Solution Deduplication (`CheckIfAlreadyInSolutions`, [`PuzzleSolutionsClass.pas:90-142`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzleSolutionsClass.pas#L90-L142))**:
   - Active when `Options.SaveSolutions = true` and `Options.AllowDoubles = false`.
   - Tests the new `SolObj` against all existing solutions under all **24 proper rotations** and each rotation **mirrored on Y (`taMirror`, axis 1)** (48 total octahedral symmetries, skipping rotations whose bounding box `Max` doesn't match).
   - `CheckIfSameObject` ([`PuzzleSolutionsClass.pas:199-227`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzleSolutionsClass.pas#L199-L227)) checks equivalence up to piece relabeling via `PieceIndexer[1..MaxStukjes]`.
   - *Latent quirk:* line 223 (`else SolObj.Data^[tel] := Kleur`) is a harmless no-op, and `PieceIndexer` only checks forward consistency `SolObj -> pSolObj` (not explicit reverse injectivity, though equal piece counts prevent collisions in normal assemblies).

---

## 5. Solver Engine: Assembly, Inline ASM & Disassembly

[`TPuzzleSolver`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L231-L366) runs as a Delphi `TThread` looping in `Execute`:
1. `ScanPuzzelStukjes` (Analysis) — skipped if `PiecesAnalyzed` is already true (e.g., loaded from file and re-run).
2. `ZetEmMaarInElkaar` (Assembly backtracking) — calls `DoeOplossing` on each full assembly.
3. `DoeOplossing`: if `Options.Disassemble`, runs `CreateDisassembly(OplossingPos)`; if solvable (or `Disassemble = false`), checks deduplication and appends to `SolveSolutions`.
4. `SolveSolutions.Sort`: sorts solutions ascending by `SolPos.OplCount` (fewest moves first).

### 5.1 Bitboard Representation (`CreateAllPieceBits`, [`PuzzSolverUnit.pas:1901-2129`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L1901-L2129))

Only voxels **inside `ResultObj`** receive a bit index (`0 .. OplBlokCount - 1`).
`NrOfBitBytes = ((NrOfBits + 31) div 32) * 4`, `NrOfBitCardinals = NrOfBitBytes div 4`.

Each valid placement is packed into:
```pascal
TPieceBitInfo = packed record
  FromPieceNr : word;            // 1-based index into SortPieces (canonical group index)
  PlaceNr     : word;            // 1-based placement index within that piece
  BitData     : TPiecePlaceBits; // packed bitset of occupied result voxels
end;
```
Global bitmasks:
- `SolutionBits`: bits **outside** `ResultObj` start as `1`; bits inside `ResultObj` start as `0`. Placed pieces are OR'd in.
- `PreFillerBits`: all `0` when `EmptyRoomInPuzzle == 0` (exact packing). When `EmptyRoomInPuzzle > 0`, all bits start as `1`, and if `Options.OmtrekGesloten`, bits belonging to `EdgeObj` are cleared to `0` (forcing the shell to be filled while allowing interior holes).
- `PieceSetMasks[level]`: 2 DWORDs (64 bits). Bit `PieceNr` (1-based! Bit 0 stays `1`) is `0` for active unplaced unique pieces and `1` for already-placed or non-existent pieces.
- `AllPieceCounts[PieceNr]`: remaining multiplicity of identical piece group `PieceNr`.

### 5.2 Assembly Search & Inline x86 Assembly Blocks

All inline `asm` blocks live in [`PuzzSolverUnit.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas) (plus third-party SIMD/FPU helpers in [`Alg/Geometry.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/Alg/Geometry.pas), which is not used by the solver).

| Routine / Lines | Purpose | Exact Logic (for clean non-asm port) |
| --- | --- | --- |
| `SetBit` ([`L1804-1812`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L1804-L1812)) | Write single bit | `BTS`/`BTR` at `[P]` bit `Index` (`if value { bits[w] |= 1<<b } else { bits[w] &= ~(1<<b) }`). |
| `GetBit` ([`L1814-1820`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L1814-L1820)) | Read single bit | `BT` + `SBB EAX,EAX; AND EAX,1` (`(bits[w] >> b) & 1 != 0`). |
| `CreateNextLevelSolutions` ([`L2163-2404`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L2163-L2404)) | Forward-checking filter for next recursion level | **1.** If `DoFixedBitSolve`, find lowest zero bit in `PreFillerBits \| SolutionBits` (`NOT` + `BSF`) into `FixedBitNr` (else `-1`).<br>**2.** Clear `FillerBits`.<br>**3.** Copy `PieceSetMasks[level-1]` to `PieceSetMasks[level]`; if `RemovePieceNr != 0` (last copy of that group placed), set bit `RemovePieceNr`.<br>**4.** Copy `PieceSetMasks[level]` to `PieceSetBits`.<br>**5.** Read previous level list `prev = SolPieceBits[0, level-1]`, output lists `curr0 = SolPieceBits[0, level]` and `curr1 = SolPieceBits[1, level]`.<br>**6.** If `CopyFrom > 0`, skip first `CopyFrom` entries of `prev` (breaks permutation symmetry between identical pieces).<br>**7.** For each placement `p` in `prev`: skip if `p.FromPieceNr == RemovePieceNr`; test `(SolutionBits & p.BitData) == 0` across all `NrOfBitCardinals`; if disjoint, OR `p.BitData` into `FillerBits`, set bit `p.FromPieceNr` in `PieceSetBits`, and append `p` to `curr1` (if `FixedBitNr >= 0` and bit `FixedBitNr` is set in `p.BitData`) else to `curr0`.<br>**8.** Return `true` iff `(SolutionBits \| PreFillerBits \| FillerBits) == ~0` (all required voxels still coverable) **AND** `PieceSetBits == ~0` (all remaining pieces still have ≥1 placement). |
| `DoScan` suffix truncation ([`L2466-2511`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L2466-L2511)) | Exact tail pruning when not branching on a fixed bit | Starts with `PieceSetBits = PieceSetMasks[level]`. Walks backwards from `CountTo` down to `1` in `curr0`, setting bit `p.FromPieceNr` in `PieceSetBits` for each placement. Stops at the first index where `PieceSetBits == ~0` and lowers `CountTo` to that index. (Any start index beyond it cannot cover all remaining pieces.) |
| `DoScan` add piece ([`L2535-2550`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L2535-L2550)) | Place candidate | `SolutionBits[i] |= p.BitData[i]` for `i = 0..NrOfBitCardinals-1`. |
| `DoScan` remove piece ([`L2566-2582`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L2566-L2582)) | Backtrack candidate | `SolutionBits[i] &= ~p.BitData[i]` for `i = 0..NrOfBitCardinals-1`. |
| `SearchAndPlaceFixedBit` ([`L2607-2728`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L2607-L2728)) | Alternate MRV / fixed-bit solver *(hidden & broken)* | Finds first empty bit in `SolutionBits`, looks up pre-indexed placements in `FixedBitIndex[bit]`, recurses placing/removing. **Do not port verbatim** — checkbox `ScanForPlacementCheck` is hidden (`Visible = False`) and has known bugs (see §5.4). |

**Note on `CopyFrom` symmetry breaking ([`L2558-2561`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L2558-L2561)):**
When recursing with `PlacingForFixedBit == false`, `DoScan` passes `CopyFrom = MoNr`. Wait: because `RemovePieceNr` is zeroed if `AllPieceCounts[RemovePieceNr] > 0` (`L2421-2423`), identical copies of a piece are only placed in **strictly increasing index order** in the candidate list — Wait: in fact, `CopyFrom = MoNr` applies even when `RemovePieceNr` is distinct (classic lexicographic ordering over ALL pieces' placements, since every placement combination of all pieces appears in a unique sorted order in `SolPieceBits[0]`). When `PlacingForFixedBit == true`, it passes `CopyFrom = 0` because the branch chose a specific voxel instead of a list prefix.

### 5.3 Disassembly Move-Sequence Search (`CreateDisassembly`, [`PuzzSolverUnit.pas:2835-3626`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L2835-L3626))

A solved assembly is validated as **physically separable** by iteratively extracting pieces (or sub-assemblies) using **6-axis rectilinear sliding moves** (no rotations during disassembly):

1. **Pairwise Directional Distance Cache (`CreateDistanceArray`, [`L2835-3221`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L2835-L3221))**:
   - Populates `DistanceArray[A, B, axis]` (`ShortInt`, `1..3` = X, Y, Z), initialized to `127` ("never collides").
   - Recomputes pairs only when at least one piece moved since the previous call (cached via `RotationCacheInfo`).
   - Computes world-space AABBs `I3D1..I3D2` (piece `A`) and `I3D3..I3D4` (piece `B`), ignoring pieces with `|pos| >= 100`.
   - For each axis (e.g., Z): if the perpendicular axes (X, Y) overlap, casts rays along the overlapping X/Y columns tracking last seen voxel coordinate of `A` (`Z1`) and `B` (`Z2`):
     - Seeing `A` after `B`: updates `DistanceArray[B, A, axis] = min(..., Z1 - Z2 - 1)`
     - Seeing `B` after `A`: updates `DistanceArray[A, B, axis] = min(..., Z2 - Z1 - 1)`
   - Semantics: `DistanceArray[A, B, axis] == 0` means `A` is in direct contact with `B` in the `+axis` direction (so moving `A` along `+axis` pushes `B`, and moving `B` along `-axis` pushes `A`). A positive value `d` is the maximum free slide before collision.

2. **Axis Direction Convention (`DoAddMove`, [`L3362-3389`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L3362-L3389))**:
   - `Angle = +1, +2, +3` moves **negative** (`-X, -Y, -Z`).
   - `Angle = -1, -2, -3` moves **positive** (`+X, +Y, +Z`).
   - `HitCount` lookup matches: `if Angle > 0 then DistanceArray[P2, P1, Angle] else DistanceArray[P1, P2, -Angle]`.

3. **BFS Extraction Loop (`GetAPieceOutOfThePuzzle`, [`L3249-3560`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L3249-L3560))**:
   - Sets `Piece1Index` = lowest-index piece still in puzzle (`not OutOffPuzzle`).
   - Sets `MaxPiecesToMove = max(1, PiecesStillInPuzzleCount div 2)` (prevents translating the entire assembly as a rigid body).
   - Maintains breadth-first frontiers `MoveCache1` / `MoveCache2` (ping-ponged) and visited-state table `PrevMoves[1..MaxMovesPerPiece]`, each storing positions **relative to `Piece1Index`** (ignoring removed pieces) so global translations don't create duplicate states.
   - Expands each state over all 6 directions `AngleTel ∈ {-3,-2,-1,1,2,3}` and all active pieces (`not OutOffPuzzle[p] and SubMoveLevel[p] == 0`):
     - **Immediate back-and-forth / repeat pruning**: skips if `NewMove.FromPieces[p]` and `abs(NewMove.Angle) == abs(AngleTel)`.
     - **Rigid-group closure (`DoMovePiece`)**: recursively collects all pieces transitively blocked (`HitCount == 0`) up to `MaxPiecesToMove`, tracking minimum positive `HitCount` as `MaxMoveLen`.
     - If `MaxMoveLen < OutOfPuzPos`: enqueues **every** integer slide distance `1..MaxMoveLen`.
     - If `MaxMoveLen == OutOfPuzPos` (**free exit!**):
       - **Single piece (`MoveCount == 1`)**: moves piece to `±OutOfPuzPos` (`±41`), marks `OutOffPuzzle[PieceNr] = true`, decrements `PiecesStillInPuzzleCount`, backtracks path into `OplPos`.
       - **Sub-assembly (`MoveCount > 1`)**: moves group by `2 * ResultObj.Max[axis]` (detaches visually without marking permanently removed), **pushes** all remaining stationary pieces onto `SubMoveLevel` (incrementing `SubMoveLevel[q]` and decrementing `PiecesStillInPuzzleCount` for those transitioning `0 -> 1`). Once the detached sub-assembly finishes separating (`PiecesStillInPuzzleCount == 0`), `PopSubMoves` decrements `SubMoveLevel` and restores pieces with `SubMoveLevel == 0` to continue disassembling the remaining cluster!

4. **Shift Conversion (`CreateShiftsFromMoves`, [`L3562-3590`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L3562-L3590))**:
   - Computes per-step delta `Verpl = OplPos[t] - OplPos[t-1]` and collects indices of moved pieces into `OplShift[t]`.
   - Note: decrements `OplPos.OplCount` by 1 at line 3589 (author commented `{!!!!!!!!! is dit wel goed??????????}` — worth checking off-by-one behavior against `test-data/` shift lists).

### 5.4 Known Bugs & Quirks in the Legacy Solver Code

1. **`CreateDistanceArray` copy-paste bug** ([`PuzzSolverUnit.pas:3124`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L3124), [`3165`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L3165)): Y-axis and X-axis non-overlapping branches compute `SmallestVal := I3DMinTo.Z - I3DMinFrom.Z - 1` instead of `.Y` and `.X`, which can cause premature early-exit on `SmallestValReached >= 1`.
2. **`SearchAndPlaceFixedBit` bugs** ([`PuzzSolverUnit.pas:2607-2728`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L2607-L2728)): `EAX` is not zeroed before `OR EAX, [EDI+EDX]` (line 2620); `SolutionBitInfo` indexed 0-based while `CreateViewableAssemblie` reads 1-based; `ScanFixedBitUpdateTracker` called twice on unwind; 16-bit `dec CX`.
3. **16-bit loop counter** (`dec CX`) in `CreateNextLevelSolutions` ([`L2340, L2351`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L2340)): safe only up to 65,535 placements (`32 * 2000 = 64,000`).
4. **Thread-safety & `TPuzzleSolver` global asm state**: `SolutionBits`, `FillerBits`, `PieceSetBits`, `SolPieceBits`, `AllPieceCounts`, `RecurseCount`, `FixedBitNr`, `MoveCache1/2`, `PrevMoves` are **unit-level globals** — only one solve can run at a time.
5. **Linear `PrevMoves` deduplication**: `CompareMem` loop over `1..PrevMovesCount` is $O(N^2)$ per BFS wave (a hash set in the port will be dramatically faster).
6. **Memory leak in `TPuzzleSolution.Destroy`** ([`PuzzleSolutionsClass.pas:245-250`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzleSolutionsClass.pas#L245-L250)): frees `SolPos.OplPos` and `SolObj`, but forgets `FreeMem(SolPos.OplShift, ...)`.
7. **Incomplete `FreeMem` sizes** in `ZetEmMaarInElkaar` ([`PuzzSolverUnit.pas:2797-2798`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolverUnit.pas#L2797-L2798)): misses the `+4` byte header when freeing `SolPieceBits`.
8. **Silent `OPTIONS` omission**: `Options.ScanForPlacement` is not persisted in `.puz`.
9. **3D renderer double-copy race**: `T3DPuzzelDraw.UpdateForNextFrame` reads `EditLink.ObjData` via raw `move(...)` wrapped in a broad `try/except`.

---

## 6. UI Forms, Frames & Features

### 6.1 Main Window — `TPuzSolveForm` ([`PuzzMain.PAS`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzMain.PAS), [`PuzzMain.dfm`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzMain.dfm))
- **Startup sequence** ([`PuzzleSolver3D.DPR`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzleSolver3D.DPR)): shows `AboutBox` modal if `DemoMode`, shows `SplashForm`, creates main form, preferences, and about forms. Restores geometry, `EditWidth`, `FullScreen`, and auto-reopens `LastFile` from `HKCU\Software\PuzzleSolver3D`.
- **Main Menu**:
  - **File**: New, Open (`*.puzzel;*.puzzle;*.puz`), Save, Save As (auto-`.puz`, `.~puz` backup, disabled in demo), Exit.
  - **Edit**: Undo (bound to `EditRaster.UndoAvail`), Info (toggles editable `Memo` overlay for `PuzzleInfo` with `"Store"` button), Preferences *(hidden, `Visible = False`)*.
  - **View**: Mode radio items (**Pieces**, **Result**, **Solve**, **Play**), Full screen (re-parents main menu into right-click `PopupMenu` and hides status bar), Toolbar, Toolbar text, Editor (`LeftPanel`), Control (3D control & zoom panels), Solve engine output (read-only live-updating `Memo` overlay of `PuzzleLog`).
  - **Help**: Contents / Search / How to Use Help *(all disabled)*, About / Registration.
  - **Debug** *(hidden)*: Quick resize presets `640×480`, `800×600`, `1024×768`.
- **Toolbar**: Open, Save | Pieces, Result, Solve, Play | Undo *(never enabled — link commented out at `L353`)*, Info + animated hover logo (`TAnimatedImageList`).
- **Demo/Registration Ticker (`Panel1`)**: Scrolls `OriginalDemoString` in demo mode (draggable with mouse), or shows `"Registered to: <LicenceName>"` briefly and hides.
- **3D Viewport Double-Click Zones** (`Z3DViewShowPanelDblClick`, [`L735-752`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzMain.PAS#L735-L752)): 3×3 grid — left toggles Editor, top toggles Toolbar, right/bottom toggles 3D Controls, center toggles Full screen.
- **Four Modes** (`TPuzMode`): `pmPieces`, `pmResult` (default on launch), `pmSolve` (auto-selected on File Open if `SolveAnalyzed`), `pmPlay` (displays "under construction" notice once).

### 6.2 Pieces Mode — `TPuzzelPiecesFrame` ([`PuzzPiecesFrame.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzPiecesFrame.pas))
- Owner-drawn color-coded `TListBox` (`CurrentPieceCombo`) showing pieces `1..PieceCount`.
- **New**, **Copy** (clones active piece voxels recolored to new index), **Delete** (shifts array down). All disabled once `SolveAnalyzed` is true or at `MaxStukjes = 32`.

### 6.3 Result Mode — `TPuzzelResultFrame` ([`PuzzResultFrame.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzResultFrame.pas))
- Two toggle buttons sharing `ZEdit`:
  - **"What may be filled"** (`ResultObj`, color index `1`, editable size).
  - **"What must be filled"** (`EdgeObj`, color index `2`, locked to `ResultObj.Max`; auto-populates via `SetDefaultEdgeObj(false)` if not yet edited; editing sets `EdgeObjEdited = true`).

### 6.4 2D Voxel Slice Editor — `TPuzzelEditFrame` ([`PuzzEditFrame.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzEditFrame.pas)) + `TEditRaster` ([`Alg/AKEditRaster.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/Alg/AKEditRaster.pas))
- Left-click / drag paints `DrawColor`; right-click / drag erases (`0`).
- Vertical `EditTrackBarZ` selects Z slice (shows faint ghosting of slices `Z+1` and `Z+2` darkened via `ChangeColor`).
- Checkered shading (`(Z+X+Y) and 1`) + cross-hatched hover highlight (mirrored across symmetry/stream axes).
- Single-level Undo buffer (`SaveForUndo` / `DoUndo`).
- Three tabs:
  - **Size**: X, Y, Z scrollbars (`1..24`) and read-only numeric displays (resizes object).
  - **Tools**: Mirror-drawing symmetry toggles (`X`, `Y`, `Z`) and full-line stream toggles (`X`, `Y`, `Z`).
  - **Transform**: Move (`±X`, `±Y`, `±Z`), Rotate 90° (`X`, `Y`, `Z`), Mirror (`X`, `Y`, `Z`). (`Button1Click -> DoTrim` exists in code but has no visible button in the `.dfm`.)

### 6.5 Solve Mode — `TPuzzelSolveFrame` ([`PuzzSolveFrame.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSolveFrame.pas))
Three tabs in `SolvePageControl`:
1. **Analyze**: `Analyze pieces` button, `PuzzleAnalyzeList` (`Nr.`, `Blocks`, `Positions` + `All` summary row), `AnlyzePiecePositionTrack` slider previewing candidate placements in the 2D slice editor / 3D view.
2. **Solving**:
   - Action button: `Start solving` / `Interrupt solving` / `Continue solving` / `Finished`.
   - `Clear solutions` button (with confirmation dialog).
   - `SolveInfoPanel` status line.
   - Sub-tabs:
     - **Progress**: Progress bar (`0..10000`, `0.001%` display), `Estimated time left`, `Elapsed time`, `Assemblies`, `Solutions`.
     - **Tracking**: Current action label, checkboxes to watch `Assembling` and `Disassembling` live in 2D/3D, `SolveSpeed` slider (`0..500`; `0` enables single-step `Next` button).
     - **Statistics**: `Pieces checked`, `Piece placed`, `Difficulty` (`backtracks/solution` and `placements/solution`).
   - **Solve options**: `Save solutions` (default on), `Solve disassembly` (default on), `Outer limits of result must be filled` (default on), `Allow symetric/mirrored solutions` (default off), `Use fixed positions for solving` *(hidden, `Visible = False`)*.
   - **Priority**: Thread priority trackbar (`0=IDLE` .. `6=HIGHEST+1`, default `3=NORMAL`).
3. **Solutions**:
   - `Select solution` slider (`1..Count`) with `i/N` label and `Shift levels` label (`GetOplInfoStr`).
   - `Disassembly progress` slider (`1..OplCount`), auto-play `AutoInEnUit` toggle (ping-pong animation via `InEnUitElkaarTimer`), `Explode` toggle (pushes pieces radially outward from center).
   - `SolveOplPiece` owner-drawn `TCheckListBox` (toggle checkboxes to render pieces as wireframe/transparent; right-click piece in 3D also toggles).
   - `ShowPiecePanel`: embedded secondary `T3DPuzzelDraw` auto-rotating preview of the selected piece (in its solution orientation if known).

### 6.6 Play Mode — `TPuzzelPlayFrame` ([`PuzzPlayFrame.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzPlayFrame.pas)) *(Experimental / Under Construction)*
- Top `Assemblies` selector slider (`SolveCurrentOpl`).
- **Assembling** tab: manual piece checklist (`Nr.`, `Choose position`, `Position`), `Posible positions` slider, right-mouse drag snaps piece to nearest valid placement in 3D, `Add to assemblies` (dedup + optional disassembly check), `Get from assemblies`.
- **Disassembling** tab: right-mouse drag slides pieces along projected screen axes using `DistanceArray` (cascading pushing up to `(PieceCount+1) div 2` pieces), `Interlocking information` `TTreeView` (dependency tree up to depth 3), `Analyze possible moves` button expanding a `MoveTree` of legal moves.

### 6.7 3D Viewport — `TPuzzel3DViewFrame` ([`Puzz3DViewFrame.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/Puzz3DViewFrame.pas)) + `T3DPuzzelDraw` ([`Puzz3DThread.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/Puzz3DThread.pas))
- **Dual renderer**:
  - **Default Software GDI**: face-culled quads (internal faces between same-piece voxels culled; winding culled using `GetAKAngle`), painter's algorithm Z-sort via `SortedList`, checkered parity shading (`(X+Y+Z) and 1`), double-buffered via `MemDC`/`MemBM` + `BitBlt`.
  - **Experimental OpenGL 1.1**: shows "under construction" warning once; supports chamfered bevel edges (`DiagonalEdgeSize`), single light `GL_LIGHT3`, 128×128 mipmapped textures from `ImageList1` (None / Wood 1 / Wood 2 / Wood 3), and toggles for color/light/texture.
- **Interaction & Controls**:
  - Left-drag rotates camera; hover hit-tests frontmost quad (`CheckIfCoordinatesInPolygon`) and triggers `OnMouseOverPiece`; right-drag forwarded to active mode (`OnRightMouseDown/Drag/Up`).
  - Toggle buttons: `Animations` (slide-out object transition + move interpolation), `Drawing` (white-background B&W line-drawing mode), `Open` (shrinks voxel faces for interior x-ray view), `Edge` (black voxel outlines), `OpenGL`, `Texture`.
  - `Rotate` group: `X`/`Y`/`Z` jog scrollbars (spring back to `1800` on release) and `AutoRotate` buttons swapping in `-30..+30` speed trackbars.
  - Camera presets: `Reset position`, `Position 1`, `Position 2` (right-click saves current matrix, left-click restores) + `ScrollBar1` linear-normalized interpolation between saved matrices 1 and 2.
  - `Zoom` scrollbar (`30..700`) + `AutoZoom` button.

### 6.8 Auxiliary Dialogs & Components
- **`TAboutBox`** ([`PuzzAboutForm.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzAboutForm.pas)): scrolling credits (`Puzzelsolver 3D`, version, `© Copyright 2000`, `KMN software`, registered name or Name/Key entry + `Register`/`Demo` buttons).
- **`TSplashForm`** ([`PuzzSplash.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzSplash.pas)): centered splash image with 5s timer and click-to-close; hidden `http://www.kmn.info` label.
- **`TPreferencesForm`** ([`PuzzPrefferencesForm.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzPrefferencesForm.pas)): unimplemented stub dialog (`3D-Options`: Auto zoom, Show editlayer, Show current position; empty `2D-Options` tab; `Apply` disabled).
- **`TColorFrame`** ([`Alg/AKColors.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/Alg/AKColors.pas)): RGB sliders + `Random` + `TColorDialog` frame (compiled in `.dpr`, commented out in `PuzzEditFrame.pas`).
- **Key generators** ([`PS3DKeyGen.dpr`](file:///home/andre/dev/Personal/PuzzleSolver3D/PS3DKeyGen.dpr), [`PuzzKeyGen.dpr`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzKeyGen.dpr), [`PuzzKeyGenU.pas`](file:///home/andre/dev/Personal/PuzzleSolver3D/PuzzKeyGenU.pas)): CLI and GUI generators matching `GetLicenceKeyValue(...) == 376`.
