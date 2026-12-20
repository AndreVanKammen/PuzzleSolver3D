{.$DEFINE TIMERS}
Unit PuzzSolverUnit;
{$B-}
interface
{
Puzzle:
  De verzameling van alle objecten

Analyse:

  Analyse van alle stukjes dit moet alle type opbouwen en een pieceplacement lijst genereren.
  Deze lijst moet op te slaan en in in te lezen en te bewerken zijn
  Kijken welke stukjes gelijk zijn en symetrie verwijderen

Assemble:
  Input:  Piece Offset List
          PiecePlacement List

  Output: Oplossing array 1..maxstukjes of PiecePlaceMentNr

  Bijhouden waar hij is gebleven per recursie.
  Versie bijhouden van assemble engine. Als deze veranderd dan niet compatible met afbreken van vorige
  Oplossing opslaan als piece placement nr's van

DisAssemble:
  Input:  Pieceplacement List
          Oplossing array 1..maxstukjes of PiecePlaceMentNr

}
uses
  Math,
  classes, {TThread}
  Dialogs, {!!! deze hoort hier niet}
  PuzzDef,
  PuzzleSolutionsClass,
  AKGraphics,
  AKTypes,
  Windows,
  AkStrings,
  SysUtils,
  SortList;

const
  OptimaliseerSchuif  : boolean = true;
  Xas = 1;
  Yas = 2;
  Zas = 3;

const
  NrOfPieceSetCardinals = (MaxStukjes+32) div 32;

type
  TPieceSetBits = packed array[1..NrOfPieceSetCardinals] of cardinal;

  {Types for binary compare}
  TPiecePlaceBits = packed array[1..(PuzzelMaxDataSize+31) div 32] of cardinal;
  PPiecePlaceBits = ^TPiecePlaceBits;

  PPieceBitInfo = ^TPieceBitInfo;
  TPieceBitInfo = packed record
    FromPieceNr : word;
    PlaceNr     : word;
    BitData     : TPiecePlaceBits;
  end;

  PAllPieceBits = ^TAllPieceBits;
  TAllPieceBits = packed record
    PlacementCount : integer;
    PlacementInfo  : array[1..MaxMogOffsets*MaxStukjes] of PPieceBitInfo;
  end;
var
  AllPieceBits       : PAllPieceBits = nil;

type
  TPiecePlacementInfo = record
    PiecePlacementList : PPlacementInfo;
  end;
  TPiecePlacementList = array[TPieceNr] of TPiecePlacementInfo;

  TPuzzleSolver = class;
  TPuzzle = class
    PieceCount       : word;                                    //Aantal stukjes
    PieceObj         : array[TPieceNr] of TObject3DRecord;      //Vorm van de stukjes in XYZ raster
    ResultObj        : TObject3DRecord;                         //Vorm van het resultaat in XYZ raster
    EdgeObj          : TObject3DRecord;                         //Vorm van het resultaat in XYZ raster
    EdgeObjEdited    : boolean;

    PuzzleSolver     : TPuzzleSolver;                           //De solve engine
    SolveSolutions   : TPuzzleSolutions;                        //De door de solver gevonden oplossingen
    PlaySolutions    : TPuzzleSolutions;                        //De door de user gevonden oplossingen

    PuzzleStats      : TPuzzleStats;                            //Statistiek gegevens over het solven van de puzzel
    PuzzleLog        : TStrings;                                //Het log van de solver
    PuzzleInfo       : TStrings;                                //De door de gebruiker getypte info over de puzzel
    PiecePlacements  : TPiecePlacementList;                     //Alle mogelijke posities van de stukken
    Options          : TSolveOptions;                           //De solve opties

    BusySolving      : boolean;                                 //Is de solver bezig op dit ogenblik
    SolveAnalyzed    : boolean;                                 //Hebben we de stukken al geanalyseerd
    SolveStart       : boolean;
    SolveFinished    : boolean;
    PiecePlacementsSet : boolean;

{    RestartPositions : array[TPieceNr] of integer;}
    Modified         : TModified;
    FileName         : string;

  private
    procedure SaveStukToFile(  var T        : text;
                             const StukNaam : string;
                               var Obj      : TObject3Drecord;
                                   Color    : byte;
                                   ExtraParam : string = '');

    procedure DoSolveStart    ;
    procedure DoSolveFinish   ;
    procedure DoUpdateTracker ;
    procedure DoAnalyzeResult ;
  public
    OnSolveStart    : TNotifyEvent;
    OnSolveFinish   : TNotifyEvent;
    OnUpdateTracker : TNotifyEvent;
    OnAnalyzeResult : TNotifyEvent;

    constructor Create;
    destructor Destroy; override;

    procedure NewPuzzle;

    procedure LeesPuzzelIn(Const FNaam : string);
    procedure SavePuzzel(const FNaam : string);

    procedure ClearSolutions(DoSuspendSOlver : boolean = false);
    procedure SetDefaultEdgeObj(DoFirstLastRand : boolean);
  end;

  TSolveAction = (saWaiting,saAnalyzing,saAssembling,saDisassembling,saAborted,saFinished,saError);
  {Hieronder een aantal variabelen die door de engine gebruikt worden om sneller met de stukjes te kunnen werken
   stukjes worden omgezet van een 3D array naar een 2D array waarbij van alle aanwezige stukjes de offset wordt
   opgeslagen}


  POffsetArray = ^TOffsetArray;
  TOffsetArray = packed array[1..PuzzelMaxDataSize] of TPuzzleOffset;

{  PPieceRotationOffsets = ^TPieceRotationOffsets;}
  TRotationOffsets = class
    Max         : TInt3D;
    OffsetCount : integer;
    Offsets     : POffsetArray;
    RotObj      : TObject3DRecord;

    constructor Create(var Obj         : TObject3DRecord;
                           DestMax     : TInt3D;
                           ScanValue   : byte;
                           RotateNr    : TRotationNr);

    function    PasEnPlaatsInOplossing(var Obj       : TObject3DRecord;
                                           StartOffs : TPuzzleOffset;
                                           Color     : byte) : boolean;

    procedure   PlaatsInOplossing(var Obj       : TObject3DRecord;
                                      StartOffs : TPuzzleOffset;
                                      Color     : byte);

    function    PastInOplossing(var Obj       : TObject3DRecord;
                                    StartOffs : TPuzzleOffset) : boolean;

    function    CheckEqual(var pRotationOffsets : TRotationOffsets) : boolean;
{    function    CheckEqualAtOffset(    StartOffset: integer;
                                   var pRotationOffsets: TRotationOffsets): boolean;}
    destructor  Destroy; override;
  end;
  TPieceRotations = array[TRotationNr] of TRotationOffsets;

  XYZArray    = array[1..PuzzelMaxDataSize] of TInt3D;

  GoedeOplossingPtr = ^GoedeOplossingType;
  GoedeOplossingType = record
    Max     : TInt3D;
    Offsets : POffsetArray;
    XYZ     : ^XYZArray;
  end;

  PStukInfo = ^TStukInfo;
  TStukInfo = record
    StukIndex     : byte;            {Als het stuk gelijk is aan een ander}
                                     {stuk dan is de StukIndex gelijk aan}
                                     {dat stuknummer}
    PieceCount     : byte;

    BlockCount     : word;
    Rotations      : TPieceRotations;   {Alle rotaties van dit stukje in offsets t.o.v. het resultaat}

    PlacementInfo : PPlacementInfo;

    GO            : GoedeOplossingType;
    Kleur         : byte;
  end;


  TPieceBooleans = array[1..MaxStukjes] of boolean;
  TNewMoveRecord = record
    FromNr     : integer;     {Wat was de index van het vorige record (tree back principe)}
    Positions  : AlleStukjesPositiesType;
    Angle      : integer;
    FromPieces : TPieceBooleans;
  end;

  {Offsets ten opzichte van het eerste stuk}
  TPosOffsets = packed Array[2..MaxStukjes] of TInt3D;
  TPrevMoveRecord = record
    FromNr    : integer;     {Wat was de index van het vorige record (tree back principe)}
    Piece1Ofs : TInt3D;      {Offset van het eerste stukje}
    Positions : TPosOffsets; {Relatieve positie van de rest}
  end;

  PMoveCache = ^TMoveCache;
  TMoveCache = record
    Moves : array[1..MaxMovesPerPiece] of TNewMoveRecord;
    Count : integer;
  end;

  StringProc = procedure(const S : string) of object;
  SchuifStukjeType = array[1..MaxStukjes,Xas..Zas,false..true] of byte;

  TRotatieBooleans = array[0..23] of boolean;
  TDistanceVar = ShortInt {integer};

  {Info voor het in de puzzel zetten van één stukje)}
  TPuzzleSolver = class(TThread)
    PuzzleData        : TPuzzle;
    EmptyRoomInPuzzle : integer;

    {Extra solve info van alles stukjes}
    StukInfo         : array[1..MaxStukjes] of TStukInfo;

    {Oplossings object}
    OplossingObj     : TObject3DRecord;
    SymetryObj       : TObject3DRecord; {Voor het scannen van de symetrie van een puzzel}

    {Schuifobject}
    SchuifObj        : TObject3DRecord;

    OplBlokCount     : word;
    OplOffsets       : POffsetArray;

    OplRandBlokCount : word;
    OplRandOffsets   : POffsetArray;

    {Positie van alle stukjes voor de oplossing}
    OplossingPos     : TOplossingPos;

    {De verschuivingen van de oplossing gaan hierin}
    OplPos           : TSolutionPos;

    CurOplCount      : word;
    CurOplPos        : array[1..MaxOplStappen] of AlleStukjesPositiesType;
    LastOplPos       : AlleStukjesPositiesType;

    CurOplShift      : TOplShift;

    NogInPuzzel       : array [1..MaxStukjes] of boolean;
    AbortSolver       : boolean;

    {Gevonden aantal OplossingenUitelkaar}
    {stats vars}
    Stats : TPuzzleStats;

{    CurrentPosCount       : array[1..MaxStukjes] of word;}

    Schuif   : array[1..MaxStukjes] of SchuifStukjeType;
    SchuifUit: array[1..MaxStukjes,Xas..Zas,false..true] of boolean;
    UitPuzzel: array[1..MaxStukjes] of byte;

    SchuifNuCount : byte;
    SchuifNu      : ShuifNuType;
    NewEnt        : SchuifEntType;

    InPuzzelCount : byte;
    WaardeGeweest : byte;

{    SamePieceCheck : array[1..MaxStukjes] of word;}
    SortPieces     : array[1..MaxStukjes] of PStukInfo;

    SolveAction : TSolveAction;

    NrOfBitBytes    : integer;

    OnUpdateTracker : TThreadMethod;
    OnShowInfo      : TThreadMethod;
    OnStart         : TThreadMethod;
    OnFinish        : TThreadMethod;
    OnAnalyzeResult : TThreadMethod;

    ShowInfoStr     : String;

    StartTime       : TDateTime;
    StartTimeSet    : boolean;

    RotatieOplossingSym : TRotatieBooleans;
    SaveOplossingSym    : TRotatieBooleans;

    PiecesAnalyzed : boolean;
    SolverClosed : boolean;

    DistanceArray : packed array[1..MaxStukjes,1..MaxStukjes,1..3] of TDistanceVar;

    TrackDisassembling : boolean;
    TrackAssembling    : boolean;

    constructor Create;
    destructor  Destroy; override;

    procedure CreateViewableAssemblie(SetAsSolution: boolean);
    procedure StartSolve(AnalyzeOnly : boolean);

    procedure LeegOplossing;

    function ScanPuzzelStukjes : boolean;

    procedure ZetEmMaarInElkaar;
    procedure UpdateStats;

    procedure CreateDistanceArray(var OplPos : TOplossingPos; CurrentPos : AlleStukjesPositiesType);
    function  CreateDisassembly(var pOplPos : TOplossingPos) : boolean;

    procedure AddInfo(const S : string);
    procedure DoeOplossing;

    procedure SetPriority(B: byte);

  private
    DoSolve   : boolean;
    DoAnalyze : boolean;

    PrevMoves      : array[1..MaxMovesPerPiece] of TPrevMoveRecord;

    MoveCache1     : TMoveCache; {Cache for disassembling}
    MoveCache2     : TMoveCache;

    RotationCache : array[1..MaxStukjes] of TRotationOffsets;
    RotationCacheInfo : array[1..MaxStukjes] of record
      Rotation : integer;
      Offset   : integer;
      Pos      : TInt3D;
    end;
{$IFDEF TIMERS}
    DisassemblyTime   : TLargeInteger;
    AssemblyTime      : TLargeInteger;
    DistanceCheckTime : TLargeInteger;
    MoveCheckTime     : TLargeInteger;
{$ENDIF}


    procedure ShowInfo(const S : string);
    procedure DoAnalyzeResult;
    procedure DoFinished;
    procedure UpdateTracker;

    procedure CleanUpPiecePlacementInfo;
    procedure DoStart;
  protected
    procedure Execute; override;

  end;

var
  ThePuzzle : TPuzzle;

implementation

(****************************************************************************************************)
(***********************************          *******************************************************)
(***********************************  PUZZLE  *******************************************************)
(***********************************          *******************************************************)
(****************************************************************************************************)

procedure TPuzzle.LeesPuzzelIn(Const FNaam : string);
var
  T         : text;
  S         : string;
  HH        : TCommandLineParser;
  FileSolveEngineVersion : integer;

  procedure AllocObj(var Obj : TObject3Drecord);
  begin
    Obj.Max.X := StrToInt(HH.ParamStr[2]);
    Obj.Max.Y := StrToInt(HH.ParamStr[3]);
    Obj.Max.Z := StrToInt(HH.ParamStr[4]);
    GetObjData(Obj);
  end;

  procedure ReadObject(var Obj : TObject3Drecord; pColor : byte);
  var
    Z,Y,X : integer;
    LineReader    : TCommandLineParser;
    Color : byte;
    Ls    : TInt3D;
    S,S2  : string;
  begin
    for Y := 0 to pred(Obj.Max.Y) do
    begin
      readln(T,S);
      LineReader := TCommandLineParser.Create(S,[',']);
      for Z := 0 to pred(Obj.Max.Z) do
      begin
        Ls.Z := Z;
        S2 := LineReader.ParamStr[succ(Z)];
        for X := 0 to pred(length(S2)) do
        begin
          Ls.X := X;
          Ls.Y := Y;

          Color := 0;
          if upcase(S2[succ(X)]) in ['A'..'Z'] then
            Color := succ(byte(upcase(S2[succ(X)]))-byte('A'));

          if upcase(S2[succ(X)]) in ['0'..'9'] then
            Color := 27+byte(upcase(S2[succ(X)]))-byte('0');

          if (pColor<>0) and (Color<>0) then
            Color := pColor;

          Obj.Data^[GetDataPos(Obj.Max,Ls)] := Color;
        end;
      end;
      LineReader.Destroy;
    end;
  end;

  procedure ReadSolution;
  var
    TmpObj     : TObject3Drecord;
    TmpSolPos  : TSolutionPos;
    TmpOplPos  : TOplossingPos;
    Tel,Tel2   : integer;
    LineReader : TCommandLineParser;
    S          : string;

  begin
    {Lees header data en afmeteingen}
    AllocObj(TmpObj);
    TmpSolPos.OplCount := StrToInt(HH.ParamStr[5]);
    fillchar(TmpOplPos,SizeOf(TmpOplPos),0);
    TmpOplPos[1].Rotation := 255; {Markeren als niet bestaand}

    for tel := 1 to (HH.ParamCount-5) div 2 do
    begin
      with TmpOplPos[tel] do
      begin
        Rotation := StrToInt(HH.ParamStr[4+(Tel*2)]);
        Offset   := StrToInt(HH.ParamStr[5+(Tel*2)]);
      end;
    end;

    {Vraag geheugen aan voor de schuifdata}
    GetMem(TmpSolPos.OplShift,TmpSolPos.OplCount*SizeOf(SchuifEntType));

    {Lees het object in}
    ReadObject(TmpObj,0);
    for Tel := 1 to TmpSolPos.OplCount do
    begin
      Readln(T,S);
      LineReader := TCommandLineParser.Create(S,[',']);
      TmpSolPos.OplShift[Tel].Verpl.X  := StrToInt(LineReader.ParamStr[1]);
      TmpSolPos.OplShift[Tel].Verpl.Y  := StrToInt(LineReader.ParamStr[2]);
      TmpSolPos.OplShift[Tel].Verpl.Z  := StrToInt(LineReader.ParamStr[3]);
      TmpSolPos.OplShift[Tel].Count    := StrToInt(LineReader.ParamStr[4]);
      for Tel2 := 1 to TmpSolPos.OplShift[Tel].Count do
        TmpSolPos.OplShift[Tel].Pieces[Tel2] := StrToInt(LineReader.ParamStr[4+Tel2]);
      LineReader.Destroy;
    end;

//    if SolveSolutions.Count >= 1500 then
//      SolveSolutions.Delete(0);
      
    SolveSolutions.Add(TmpOplPos,TmpObj,TmpSolPos);

    FreeObjData(TmpObj);
    FreeMem(TmpSolPos.OplShift,TmpSolPos.OplCount*SizeOf(SchuifEntType));
  end;

  procedure ReadRestartPositions;
  var
    Tel : integer;
  begin
    for tel := 1 to HH.ParamCount-1 do
      PuzzleStats.RecurseProgress[tel] := StrToInt(HH.ParamStr[Tel+1]);
  end;

  procedure ReadPiecePlacements;
  var
    PieceNr    : integer;
    Tel        : integer;
    LineReader : TCommandLineParser;
  begin
    PieceNr := StrToInt(HH.ParamStr[2]);
    with PiecePlacements[PieceNr] do
      if not assigned(PiecePlacementList) then
      begin
        new(PiecePlacementList);
        fillchar(PiecePlacementList^,SizeOf(PiecePlacementList^),0);
      end;

    with PiecePlacements[PieceNr].PiecePlacementList^ do
    begin
      PlacementCount := StrToInt(HH.ParamStr[3]);
      if PlacementCount>MaxMogOffsets then
        exit;
      for Tel := 1 to PlacementCount do
      begin
        Readln(T,S);
        LineReader := TCommandLineParser.Create(S,[',']);
        with Placements[Tel] do
        begin
          Offset   := StrToInt(LineReader.ParamStr[1]);
          Rotation := StrToInt(LineReader.ParamStr[2]);
        end;
        LineReader.Destroy;
      end;
    end;
  end;

  procedure ReadStrings(var SL : TStrings);
  var
    NrOfLines  : integer;
    Tel        : integer;
  begin
    NrOfLines := StrToInt(HH.ParamStr[2]);
    for Tel := 1 to NrOfLines do
    begin
      Readln(T,S);
      SL.Add(S);
    end;
  end;

begin
  NewPuzzle;
  FileSolveEngineVersion := 0;

  if IoResult <> 0 then;

  assign(T,FNaam);
  reset(T);
  if IoResult <> 0 then
    exit;

  while not eof(T) do
  begin
    readln(T,S);
    HH := TCommandLineParser.Create(S,[',',' ']);
    if HH.CheckCommand('STUK') or HH.CheckCommand('PIECE') then
    begin
      inc(PieceCount);
      AllocObj(PieceObj[PieceCount]);
      ReadObject(PieceObj[PieceCount],PieceCount);
    end
    else
    if HH.CheckCommand('OPLOSSING') or HH.CheckCommand('RESULT') then
    begin
      AllocObj(ResultObj);
      ReadObject(ResultObj,1);
    end
    else
    if HH.CheckCommand('EDGE') then
    begin
      AllocObj(EdgeObj);
      ReadObject(EdgeObj,2);
      EdgeObjEdited := true;
    end
    else
    if HH.CheckCommand('SOLUTION') then
      ReadSolution
    else
    if HH.CheckCommand('FINISHED') then
    begin
      SolveAnalyzed := true;
      SolveStart    := true;
      SolveFinished := true;
    end
    else
    if HH.CheckCommand('ABORTED') then
    begin
      SolveAnalyzed := true;
      SolveStart    := true;
      ReadRestartPositions;
      if FileSolveEngineVersion<>SolveEngineVersion then
      begin
        ShowMessage('The solving engine in this version has changed, you cannot continue solving '+
                    'with this version of Puzzlesolver 3D. If you want to continue solving instead '+
                    'of having to start over you will have to use the older version of puzzlesolver 3D. '+
                    'In this version the current solving state will be reset.');
        fillchar(PuzzleStats.RecurseProgress,SizeOf(PuzzleStats.RecurseProgress),0);
        SolveAnalyzed := false;
        SolveStart    := false;
      end;
    end
    else
    if HH.CheckCommand('ANALYZED') then
    begin
      SolveAnalyzed := true;
    end
    else
    if HH.CheckCommand('ENGINEVERSION') then
    begin
      FileSolveEngineVersion := StrToInt(HH.ParamStr[2]);
    end
    else
    if HH.CheckCommand('STATS') then
    begin
      with PuzzleStats do
      begin
        OplossingenUitelkaar := StrToInt64(HH.ParamStr[2]);
        OplossingenInElkaar  := StrToInt64(HH.ParamStr[3]);
        TotalPieceChecked    := StrToInt64(HH.ParamStr[4]);
        TotalPieceBackTrack  := StrToInt64(HH.ParamStr[5]);
        TotalPieceFit        := StrToInt64(HH.ParamStr[6]);
        Progress             := StrToInt64(HH.ParamStr[7]);
        MSecsLeft            := StrToInt64(HH.ParamStr[8]);
        MSecsEllapsed        := StrToInt64(HH.ParamStr[9]);
      end;
    end
    else
    if HH.CheckCommand('PIECEPLACEMENTS') then
    begin
      ReadPiecePlacements;
    end
    else
    if HH.CheckCommand('INFORMATION') then
    begin
      ReadStrings(ThePuzzle.PuzzleInfo);
    end
    else
    if HH.CheckCommand('SOLVELOG') then
    begin
      ReadStrings(ThePuzzle.PuzzleLog);
    end
    else
    if HH.CheckCommand('OPTIONS') then
    begin
      byte(Options.OmtrekGesloten) := StrToInt(HH.ParamStr[2]);
      byte(Options.Disassemble   ) := StrToInt(HH.ParamStr[3]);
      byte(Options.SaveSolutions ) := StrToInt(HH.ParamStr[4]);
      byte(Options.AllowDoubles  ) := StrToInt(HH.ParamStr[5]);
    end;
    HH.Destroy;
  end;
  close(T);
  FileName := FNaam;
  PuzzleSolver.Stats := PuzzleStats;
  if SolveAnalyzed then
    PuzzleSolver.StartSolve(true);
end;

procedure TPuzzle.SaveStukToFile(  var T          : text;
                                 const StukNaam   : string;
                                   var Obj        : TObject3Drecord;
                                       Color      : byte;
                                       ExtraParam : string);
var
  S : string;
  B : byte;
  Sc : TInt3D;
  X,Y,Z : SmallInt;
begin
  write(T,StukNaam+' '+IntToStr(Obj.Max.X)+','+
                       IntToStr(Obj.Max.Y)+','+
                       IntToStr(Obj.Max.Z));
  if ExtraParam<>'' then
    writeln(T,','+ExtraParam)
  else
    writeln(T,'');

  for Y := 0 to pred(Obj.Max.Y) do
  begin
    SC.Y := Y;
    S := '';
    for Z := 0 to pred(Obj.Max.Z) do
    begin
      SC.Z := Z;
      for X := 0 to pred(Obj.Max.X) do
      begin
        SC.X := X;
        B := Obj.Data^[GetDataPos(Obj.Max,Sc)];
        if (B<>255) and (B<>0) then
        begin
          if Color<>0 then
            B := Color;
          if B<=26 then
            S := S+char(B+64)
          else
            S := S+char(B-27+48);
        end
        else
          S := S+' ';
      end;
      S := S+',';
    end;
    SetLength(S,Length(S)-1);
    writeln(T,S);
  end;
end;

procedure TPuzzle.SavePuzzel(const FNaam : string);
var
  T   : text;
  tel : integer;
  S   : string;

  procedure SaveSolution(Sol : TPuzzleSolution);
  var
    S        : string;
    Tel,Tel2 : integer;

  begin
    with Sol do
    begin
      S := '';
      for tel := 1 to PieceCount do
        S := S+','+IntToStr(Sol.OplPos[Tel].Rotation)+
               ','+IntToStr(Sol.OplPos[Tel].Offset  );

      SaveStukToFile(T,'SOLUTION', SolObj,0,IntToStr(SolPos.OplCount)+S);
      for Tel := 1 to SolPos.OplCount do
      begin
        S := IntToStr(SolPos.OplShift[Tel].Verpl.X)+','+
             IntToStr(SolPos.OplShift[Tel].Verpl.Y)+','+
             IntToStr(SolPos.OplShift[Tel].Verpl.Z)+','+
             IntToStr(SolPos.OplShift[Tel].Count  );

        for Tel2 := 1 to SolPos.OplShift[Tel].Count do
          S := S+','+IntToStr(SolPos.OplShift[Tel].Pieces[Tel2]);

        writeln(T,S);
      end;
    end;
  end;

  procedure SavePiecePlacements(PieceNr : integer);
  var
    Tel : integer;
  begin
    if PiecePlacements[PieceNr].PiecePlacementList<>nil then
    with PiecePlacements[PieceNr].PiecePlacementList^ do
    begin
      writeln(T,'PIECEPLACEMENTS '+IntToStr(PieceNr)+','+IntToStr(PlacementCount));
      for tel := 1 to PlacementCount do
        with Placements[tel] do
          writeln(T,IntToStr(Offset)+','+IntToStr(Rotation));
    end;
  end;

  procedure SaveStringList(const Title : string; var SL : TStrings);
  var
    Tel : integer;
  begin
    if SL.Count<>0 then
    begin
      writeln(T,Title+' '+IntToStr(SL.Count));
      for tel := 0 to pred(SL.Count) do
        writeln(T,SL[Tel]);
    end;
  end;

begin
  if DemoMode then
    exit;
  FileName := FNaam;

  if FileExists(FNaam) then
  begin
    DeleteFile(ChangeFileExt(FNaam,'.~puz'));
    RenameFile(FNaam,ChangeFileExt(FNaam,'.~puz'));
  end;

  if IOResult <> 0 then;
  assign(T,FNaam);
  rewrite(T);
  if IOResult <> 0 then
    exit;

  for tel := 1 to PieceCount do
    SaveStukToFile(T,'PIECE',PieceObj[Tel],Tel);

  SaveStukToFile(T,'RESULT', ResultObj,1);
  if EdgeObjEdited then
    SaveStukToFile(T,'EDGE', EdgeObj,2);

  SaveStringList('INFORMATION',PuzzleInfo);
  writeln(T,'OPTIONS ',IntToStr(byte(Options.OmtrekGesloten))+','+
                       IntToStr(byte(Options.Disassemble   ))+','+
                       IntToStr(byte(Options.SaveSolutions ))+','+
                       IntToStr(byte(Options.AllowDoubles  ))     );

  if SolveAnalyzed then
  begin
    for tel := 1 to PieceCount do
      SavePiecePlacements(Tel);

    writeln(T,'ENGINEVERSION '+IntToStr(SolveEngineVersion));

    if SolveFinished then
      writeln(T,'FINISHED')
    else
    begin
      if SolveStart then
      begin
        S := 'ABORTED';
        for tel := 1 to PieceCount do
          S := S+','+IntToStr(PuzzleStats.RecurseProgress[tel]);
        writeln(T,S)
      end
      else
        writeln(T,'ANALYZED');
    end;
    with PuzzleStats do
      writeln(T,'STATS '+IntToStr(OplossingenUitelkaar)+','+
                         IntToStr(OplossingenInElkaar )+','+
                         IntToStr(TotalPieceChecked   )+','+
                         IntToStr(TotalPieceBackTrack )+','+
                         IntToStr(TotalPieceFit       )+','+
                         IntToStr(Progress            )+','+
                         IntToStr(MSecsLeft           )+','+
                         IntToStr(MSecsEllapsed       ));

    for tel := 1 to SolveSolutions.Count do
      SaveSolution(TPuzzleSolution(SolveSolutions[tel-1]));
    SaveStringList('SOLVELOG',PuzzleLog);
  end;

  close(T);
  Modified := tmNotModified;
  if IoResult<>0 then;
end;

procedure TPuzzle.DoAnalyzeResult;
begin
  if assigned(OnAnalyzeResult) then
    OnAnalyzeResult(Self);
end;

procedure TPuzzle.DoSolveFinish;
begin
  if assigned(OnSolveFinish) then
    OnSolveFinish(Self);
end;

procedure TPuzzle.DoSolveStart;
begin
  if assigned(OnSolveStart) then
    OnSolveStart(Self);
end;

procedure TPuzzle.DoUpdateTracker;
begin
  if assigned(OnUpdateTracker) then
    OnUpdateTracker(Self);
end;

procedure TPuzzle.ClearSolutions(DoSuspendSOlver : boolean = false);
var
  tel : integer;
begin
  SolveSolutions.Clear;
  fillchar(PuzzleStats,SizeOf(PuzzleStats),0);
  PiecePlacementsSet := false;
  SolveAnalyzed := false;
  SolveStart    := false;
  SolveFinished := false;
  for tel := 1 to PieceCount do
    if Assigned(PiecePlacements[Tel].PiecePlacementList) then
    begin
      dispose(PiecePlacements[Tel].PiecePlacementList);
      PiecePlacements[Tel].PiecePlacementList := nil;
    end;
  PuzzleLog.Clear;
  PuzzleInfo.Clear;

  if assigned(PuzzleSolver) then
  begin
    if DoSuspendSOlver then
      PuzzleSolver.Suspend;

    FreeAndNil(PuzzleSolver);
  end;

  PuzzleSolver := TPuzzleSolver.Create;
  PuzzleSolver.PuzzleData := Self;
  PuzzleSolver.Stats      := Self.PuzzleStats;
  PuzzleSolver.OnStart         := DoSolveStart    ;
  PuzzleSolver.OnFinish        := DoSolveFinish   ;
  PuzzleSolver.OnUpdateTracker := DoUpdateTracker ;
  PuzzleSolver.OnAnalyzeResult := DoAnalyzeResult ;

end;

procedure TPuzzle.NewPuzzle;
var
  tel : integer;
begin
  Modified := tmNotModified;
  ClearSolutions;

  for tel := 1 to PieceCount do
    FreeObjData(PieceObj[tel]);
  FreeObjData(ResultObj);
  FreeObjData(EdgeObj);
  EdgeObjEdited := false;
  PieceCount := 0;
end;

constructor TPuzzle.Create;
begin
  inherited;

  Options.OmtrekGesloten := true;
  Options.Disassemble    := true;
  Options.SaveSolutions  := true;
  Options.AllowDoubles   := false;

  SolveSolutions := TPuzzleSolutions.Create(true);
  PuzzleLog       := TStringList.Create;
  PuzzleInfo      := TStringList.Create;
  NewPuzzle;
end;

destructor TPuzzle.Destroy;
begin
  FreeAndNil(PuzzleLog      );
  FreeAndNil(PuzzleInfo     );
  FreeAndNil(SolveSolutions);
  inherited;
end;

procedure TPuzzle.SetDefaultEdgeObj(DoFirstLastRand : boolean);

  procedure ZoekOmtrek;
  var
    Sc    : TInt3D;
    L,N   : byte;
    P     : word;
    Z,Y,X : smallint;

    FirstBlock : integer;
    LastBlock  : integer;

    procedure AddRand(Offset : word);
    begin
      if Offset<=GetDataSize(EdgeObj.Max) then
        EdgeObj.Data^[Offset] := 2;
    end;

    procedure ClearFirstLast;
    begin
      if DoFirstLastRand then
      begin
        FirstBlock := -1;
        LastBlock  := -1;
      end
    end;

    procedure SetFirstLast;
    begin
      if DoFirstLastRand then
      begin
        if FirstBlock<>-1 then AddRand(FirstBlock);
        if LastBlock <>-1 then AddRand(LastBlock );
      end
    end;

    procedure AddOplRand(Offset : word);
    begin
      if DoFirstLastRand then
      begin
        if FirstBlock=-1 then
          FirstBlock := Offset;
        LastBlock := Offset;
      end
      else
        AddRand(Offset);
    end;

  begin
    for Z := 0 to pred(ResultObj.Max.Z) do
      for Y := 0 to pred(ResultObj.Max.Y) do
      begin
        Sc.Z := Z;
        Sc.Y := Y;
        L := 0;
        ClearFirstLast;
        for X := 0 to pred(ResultObj.Max.X) do
        begin
          Sc.X := X;
          P := GetDataPos(ResultObj.Max,Sc);
          N := ResultObj.Data^[P];
          if (L<>0) and (N=0) then
            AddOplRand(P-1);
          if (N<>0) then
          begin
            if (L=0) then
              AddOplRand(P);
            if Sc.X = pred(ResultObj.Max.X) then
              AddOplRand(P);
          end;
          L := N;
        end;
        SetFirstLast;
      end;

    for Z := 0 to pred(ResultObj.Max.Z) do
      for X := 0 to pred(ResultObj.Max.X) do
      begin
        Sc.Z := Z;
        Sc.X := X;
        L := 0;
        ClearFirstLast;
        for Y := 0 to pred(ResultObj.Max.Y) do
        begin
          Sc.Y := Y;
          P := GetDataPos(ResultObj.Max,Sc);
          N := ResultObj.Data^[P];
          if (L<>0) and (N=0) then
            AddOplRand(P-ResultObj.Max.X);
          if (N<>0) then
          begin
            if (L=0) then
              AddOplRand(P);
            if Sc.Y = pred(ResultObj.Max.Y) then
              AddOplRand(P);
          end;
          L := N;
        end;
        SetFirstLast;
      end;

    for Y := 0 to pred(ResultObj.Max.Y) do
      for X := 0 to pred(ResultObj.Max.X) do
      begin
        Sc.Y := Y;
        Sc.X := X;
        L := 0;
        ClearFirstLast;
        for Z := 0 to pred(ResultObj.Max.Z) do
        begin
          Sc.Z := Z;
          P := GetDataPos(ResultObj.Max,Sc);
          N := ResultObj.Data^[P];
          if (L<>0) and (N=0) then
            AddOplRand(P-(ResultObj.Max.X*ResultObj.Max.Y));
          if (N<>0) then
          begin
            if (L=0) then
              AddOplRand(P);
            if Sc.Z = pred(ResultObj.Max.Z) then
              AddOplRand(P);
          end;
          L := N;
        end;
        SetFirstLast;
      end;
  end;

begin
//  DoFirstLastRand := true;
  FreeObjData(EdgeObj);
  EdgeObj.Max := ResultObj.Max;
  GetObjData(EdgeObj);
  ZoekOmtrek;
end;

(****************************************************************************************************)
(***********************************          *******************************************************)
(*********************************** ANALYSIS *******************************************************)
(***********************************          *******************************************************)
(****************************************************************************************************)

constructor TRotationOffsets.Create(var Obj         : TObject3DRecord;
                                        DestMax     : TInt3D;
                                        ScanValue   : byte;
                                        RotateNr    : TRotationNr);
var
  Sc         : TInt3D;
{  Sc2        : TInt3D;
  TmpMax     : TInt3D;}
  Z,Y,X      : smallint;
  SL         : SortedList;
  TmpData    : longint;
  TmpDataPtr : ^longint;
begin
  inherited Create;
  Copy3DObj(Obj,RotObj);
  if RotateNr<>0 then
    Transform3DObject(RotObj,taRotate,RotateNr,0,0,0);
  Max := RotObj.Max;

  OffsetCount := 0;
  SL.Init(SortLongInt,4);
  for Z := 0 to pred(RotObj.Max.Z) do
    for Y := 0 to pred(RotObj.Max.Y) do
      for X := 0 to pred(RotObj.Max.X) do
        if (X<DestMax.X) and
           (Y<DestMax.Y) and
           (Z<DestMax.Z) then
        begin
          Sc.Z := Z;
          Sc.X := X;
          Sc.Y := Y;
          if RotObj.Data^[GetDataPos(RotObj.Max,Sc)]<>ScanValue then
          begin
            TmpData := GetDataPos(DestMax,Sc);
            inc(OffsetCount);
            SL.Add(TmpData);
          end;
        end;

(*
  OffsetCount := 0;
  SL.Init(SortLongInt,4);
  for Z := 0 to pred(Obj.Max.Z) do
    for Y := 0 to pred(Obj.Max.Y) do
      for X := 0 to pred(Obj.Max.X) do
      begin
        Sc.Z := Z;
        Sc.X := X;
        Sc.Y := Y;
        if Obj.Data^[GetDataPos(Obj.Max,Sc)]<>ScanValue then
        begin
          TmpMax := Obj.Max;
          DoRot(RotateNr,Sc,Sc2,TmpMax);
          if (Sc2.X<DestMax.X) and
             (Sc2.Y<DestMax.Y) and
             (Sc2.Z<DestMax.Z) then
          begin
            TmpData := GetDataPos(DestMax,Sc2);
            inc(OffsetCount);
            SL.Add(TmpData);
          end;
        end;
      end;

  Max := TmpMax;
*)
  GetMem(Offsets,OffsetCount*SizeOf(Offsets^[1]));
  Sl.ResetGet;
  OffsetCount := 0;
  while Sl.Get(pointer(TmpDataPtr)) do
  begin
    inc(OffsetCount);
    Offsets^[OffsetCount] := TmpDataPtr^;
  end;
  SL.Done;
end;

destructor TRotationOffsets.Destroy;
begin
  FreeObjData(RotObj);
  FreeMem(Offsets,OffsetCount*SizeOf(Offsets^[1]));
  inherited Destroy;
end;

function TRotationOffsets.PasEnPlaatsInOplossing(var Obj       : TObject3DRecord;
                                                     StartOffs : TPuzzleOffset;
                                                     Color     : byte) : boolean;
var
  P1,P2 : pointer;
  tel   : integer;
begin
  Result := false;
  P1     := Offsets;
  P2     := Obj.Data;

  integer(P2) := integer(P2)+StartOffs;
  for tel := 1 to OffsetCount do
  begin
    if not(byte(pointer(integer(P2)+TPuzzleOffset(P1^))^) in [0,123]) then
      exit;
    inc(integer(P1),SizeOf(TPuzzleOffset));
  end;

  dec(integer(P1),OffsetCount*SizeOf(TPuzzleOffset));
  for tel := 1 to OffsetCount do
  begin
    byte(pointer(integer(P2)+word(P1^))^) := Color;
    inc(integer(P1),SizeOf(TPuzzleOffset));
  end;
  Result := true;
end;

procedure TRotationOffsets.PlaatsInOplossing(var Obj       : TObject3DRecord;
                                                 StartOffs : TPuzzleOffset;
                                                 Color     : byte);
var
  P1,P2 : pointer;
  tel   : integer;
begin
  P1     := Offsets;
  P2     := Obj.Data;
  integer(P2) := integer(P2)+StartOffs;
  for tel := 1 to OffsetCount do
  begin
    byte(pointer(integer(P2)+word(P1^))^) := Color;
    inc(integer(P1),SizeOf(TPuzzleOffset));
  end;
end;

function TRotationOffsets.PastInOplossing(var Obj       : TObject3DRecord;
                                              StartOffs : TPuzzleOffset) : boolean;
var
  P1,P2 : pointer;
  tel   : integer;
begin
  Result := false;
  P1     := Offsets;
  P2     := Obj.Data;

  integer(P2) := integer(P2)+StartOffs;
  for tel := 1 to OffsetCount do
  begin
    if not(byte(pointer(integer(P2)+TPuzzleOffset(P1^))^) in [0,123]) then
      exit;
    inc(integer(P1),SizeOf(TPuzzleOffset));
  end;
  Result := true;
end;

function TRotationOffsets.CheckEqual(var pRotationOffsets : TRotationOffsets) : boolean;
begin
  Result := false;
  if assigned(pRotationOffsets) then
    if OffsetCount = pRotationOffsets.OffsetCount then
      if CompareMem(Offsets,
                    pRotationOffsets.Offsets,
                    OffsetCount*SizeOf(Offsets^[1])) then
        Result := true;
end;
(*
function TRotationOffsets.CheckEqualAtOffset(    StartOffset : integer;
                                             var pRotationOffsets : TRotationOffsets) : boolean;
var
  Tel : integer;
begin
  Result := false;
  if not assigned(pRotationOffsets) then
    exit;

  if OffsetCount <> pRotationOffsets.OffsetCount then
    exit;

  for tel := 1 to OffsetCount do
    if Offsets^[tel]<>(pRotationOffsets.Offsets^[tel]+StartOffset) then
      exit;

  Result := true;
end;
*)
procedure TPuzzleSolver.LeegOplossing;
var
  tel : word;
begin
  fillchar(OplossingObj.Data^,GetDataSize(OplossingObj.Max),255);
  for Tel := 1 to OplBlokCount do
    OplossingObj.Data^[OplOffsets^[tel]] := 0;
end;


procedure TPuzzleSolver.CleanUpPiecePlacementInfo;
var
  CurSt  : byte;
  Rot    : byte;
begin
  for CurSt := 1 to PuzzleData.PieceCount do
  begin
    with StukInfo[CurSt] do
    if StukIndex=CurSt then
    begin
      if PlacementInfo<>nil then
        dispose(PlacementInfo);

      {Creer alle rotaties}
      for rot := 0 to 23 do
        if assigned(Rotations[rot]) then
          FreeAndNil(Rotations[rot]);

      if GO.Offsets<>nil then
        FreeMem(GO.Offsets,BlockCount*SizeOf(TPuzzleOffset));
      if GO.XYZ<>nil then
        FreeMem(GO.XYZ,    BlockCount*SizeOf(TInt3D       ));
    end;
    fillchar(StukInfo[CurSt],SizeOf(StukInfo[CurSt]),0);
  end;

  if OplRandOffsets<>nil then
  begin
    FreeMem(OplRandOffsets,OplRandBlokCount*SizeOf(OplRandOffsets^[1]));
    OplRandOffsets := nil;
  end;

  if OplOffsets<>nil then
  begin
    FreeMem(OplOffsets,OplBlokCount*SizeOf(OplOffsets^[1]));
    OplOffsets := nil;
  end;
  PiecesAnalyzed := false;
end;

function TPuzzleSolver.ScanPuzzelStukjes : boolean;
var
  CurSt  : byte;
  StTel  : byte;
  Rot    : byte;
  tel    : integer;
//  tel2   : integer;
//  TmpMax : TInt3D;
  Z,Y,X  : smallint;
  Sc     : TInt3D;
//  Sc2    : TInt3D;
//  OffsetCount    : word;

var
  StukTotalBlokCount : word;

  procedure ScanSymetryAndSortPieces;
  var
    Tel     : integer;
    PieceNr : integer;
//    TmpPtr  : pointer;

    function SearchSymetry : boolean;
    var
      OplScanRotations : TPieceRotations;   {Alle rotaties van dit stukje in offsets t.o.v. het resultaat}
      rot    : byte;
      tel    : integer;
    begin
      Result := false;
      fillchar(OplScanRotations,SizeOf(OplScanRotations),0);

    {  fillchar(RotatieOplossingSym,sizeof(RotatieOplossingSym),true);}
      RotatieOplossingSym[0] := false; {Altijd een laten staan}

      {Scan hoe de symetrie van de oplossing}
      for rot := 0 to 23 do
      begin
        OplScanRotations[rot] := TRotationOffsets.Create(SymetryObj,SymetryObj.Max,255,rot);
        if rot>0 then
          if RotatieOplossingSym[rot] then {Hij was symetrisch}
          begin
            RotatieOplossingSym[rot] := false;
            for tel := pred(rot) downto 0 do
              if OplScanRotations[rot].CheckEqual(OplScanRotations[tel]) then
              begin
                Result := true;
                RotatieOplossingSym[rot] := true;
                break;
              end;
          end;
      end;

      for rot := 0 to 23 do
        FreeAndNil(OplScanRotations[rot]);
    end;

    procedure SortSortPos;
    type
      TCNR = (cnrEqual,cnrGreater,cnrSmaller);
    var
      Tel,Tel2 : integer;
      TmpPtr   : pointer;
      Wissel   : boolean;

      function CompareNumbers(N1,N2 : integer) : TCNR;
      begin
        if N1<N2 then
          Result := cnrSmaller
        else
          if N1=N2 then
            Result := cnrEqual
          else
            Result := cnrGreater;

      end;

    begin
      {Ja bubble sort, degene met de minste oplossingen en daarna de meeste blokjes vooraan}
      for tel := 1 to ThePuzzle.PieceCount do
        for tel2 := 1 to ThePuzzle.PieceCount-1 do
        begin
          Wissel := false;
          case CompareNumbers(SortPieces[tel2]^.PlacementInfo.PlacementCount,SortPieces[tel2+1]^.PlacementInfo.PlacementCount) of
            cnrEqual:
            case CompareNumbers(SortPieces[tel2]^.BlockCount,SortPieces[tel2+1]^.BlockCount) of
              cnrEqual:
              case CompareNumbers(SortPieces[tel2]^.StukIndex,SortPieces[tel2+1]^.StukIndex) of
                cnrEqual:   Wissel := SortPieces[tel2]^.PieceCount<SortPieces[tel2+1]^.PieceCount;
                cnrGreater: Wissel := false;
                cnrSmaller: Wissel := true;
              end;
              cnrGreater: Wissel := false;
              cnrSmaller: Wissel := true;
            end;
            cnrGreater:  Wissel := true;
            cnrSmaller:  Wissel := false;
          end;

          if Wissel then
          begin
            TmpPtr := SortPieces[tel2];
            SortPieces[tel2] := SortPieces[tel2+1];
            SortPieces[tel2+1] := TmpPtr;
          end;
        end;
    end;

  begin
    Copy3DObj(OplossingObj,SymetryObj);

    {En nu de sortlist aanmaken}
    for tel := 1 to ThePuzzle.PieceCount do
      SortPieces[tel] := @StukInfo[tel];

    SortSortPos;
    Copy3DObj(OplossingObj,SymetryObj);
    fillchar(RotatieOplossingSym,sizeof(RotatieOplossingSym),true);
    SearchSymetry;
  (*Dit is niet altijd ff goed {!!!!!!!!! beste stuk kiezen}*)
    {Symetry van stukje met meeste posities verwijderen als dat kan}

    for PieceNr := PuzzleData.PieceCount downto 1 do
      with SortPieces[PieceNr]^ do
        if PieceCount=1 then {!!! Alleen bij unieke stukjes anders gaat het mis}
        begin
          for Tel := PlacementInfo.PlacementCount downto 1 do
            if RotatieOplossingSym[PlacementInfo.Placements[tel].Rotation] then
            begin
              if AbortSolver then
                exit;
              if tel<PlacementInfo.PlacementCount then
                move(PlacementInfo.Placements[tel+1],
                     PlacementInfo.Placements[tel  ],
                     SizeOf(PlacementInfo.Placements[tel])*(PlacementInfo.PlacementCount-Tel));
              dec(PlacementInfo.PlacementCount);
            end;
  (*
          {En deze als eerste in de puzzel zetten}
          TmpPtr := SortPieces[PuzzleData.PieceCount];
          for tel := PuzzleData.PieceCount downto 2 do
            SortPieces[tel] := SortPieces[tel-1];
          SortPieces[1] := TmpPtr;
  *)
          break;
        end;

    SortSortPos;
    LeegOplossing;
  end;

  function ControleerVulling(Nr : integer) : boolean;
  var
    Tel          : integer;
    StTel        : integer;
    EmptyCounter : integer;
    TmpMO        : PPiecePlacement;
    BP2          : ^byte;
    WP           : ^word;
    StukPastNog  : boolean;
  begin
    Result := true;
    for StTel := 1 to PuzzleData.PieceCount do
      if Nr<>STTel then
      with StukInfo[StTel] do
      begin
        StukPastNog := false;
        TmpMO := @PlacementInfo.Placements;
        for Tel := 1 to PlacementInfo.PlacementCount do
        begin
          if (TMPMO^.Rotation<>255) then
            if Rotations[TMPMO^.Rotation].PasEnPlaatsInOplossing(OplossingObj,TMPMO^.Offset,123) then
              StukPastNog := true;

          inc(integer(TmpMO),SizeOf(TPiecePlacement));
        end;

        if not StukPastNog then
        begin
          Result := false;
          break;
        end;
      end;

    {De randjes moeten in ieder geval gevuld zijn}
    if Result and ThePuzzle.Options.OmtrekGesloten then
    begin
      WP := @OplRandOffsets^[1];
      for Tel := 1 to OplRandBlokCount do
      begin
        if OplossingObj.Data^[WP^]=0 then
        begin
          Result := false;
          break;
        end;
        inc(integer(WP),2);
      end;
    end;

    EmptyCounter := 0;
    {Der mag niet teveel ruimte ongevuld zijn en die 123's moeten er weer uit}
    WP := @OplOffsets^[1];
    for Tel := 1 to OplBlokCount do
    begin
      BP2 := @OplossingObj.Data^[WP^];
      if BP2^=0 then
        inc(EmptyCounter)
      else
        if BP2^=123 then
          BP2^ := 0;
      inc(integer(WP),2);
    end;

    if EmptyCounter>EmptyRoomInPuzzle then
      Result := false;
  end;

  procedure SetResultAndScanOffsets;
  var
    Rotation : TRotationOffsets;
  begin
    {copy object met verandering van nummer}
    OplossingObj.Max := PuzzleData.ResultObj.Max;
    GetObjData(OplossingObj);

    Rotation := TRotationOffsets.Create(PuzzleData.ResultObj,PuzzleData.ResultObj.Max,0,0);
    OplBlokCount := Rotation.OffsetCount;
    GetMem(                OplOffsets ,OplBlokCount*SizeOf(OplOffsets^[1]));
    move(Rotation.Offsets^,OplOffsets^,OplBlokCount*SizeOf(OplOffsets^[1]));
    FreeAndNil(Rotation);

    Rotation := TRotationOffsets.Create(PuzzleData.EdgeObj,PuzzleData.EdgeObj.Max,0,0);
    OplRandBlokCount := Rotation.OffsetCount;
    GetMem(                OplRandOffsets ,OplRandBlokCount*SizeOf(OplRandOffsets^[1]));
    move(Rotation.Offsets^,OplRandOffsets^,OplRandBlokCount*SizeOf(OplRandOffsets^[1]));
    FreeAndNil(Rotation);

    LeegOplossing;
  end;

begin
  SolveAction := saAnalyzing;
  ScanPuzzelStukjes := false;

  if not ThePuzzle.EdgeObjEdited then
    ThePuzzle.SetDefaultEdgeObj(false);

  SetResultAndScanOffsets;

  AddInfo('Calculating the positions of every piece');
  StukTotalBlokCount := 0;

  for CurSt := 1 to PuzzleData.PieceCount do
  begin
    ShowInfo('Analyzing piece '+IntToStr(CurSt));
    fillchar(StukInfo[CurSt],SizeOf(StukInfo[CurSt]),0);
    with StukInfo[CurSt] do
    begin
      Kleur     := CurSt;
      StukIndex := CurSt;

      {Creer alle rotaties}
      for rot := 0 to 23 do
      begin
        if AbortSolver then
          exit;

        Rotations[rot] := TRotationOffsets.Create(PuzzleData.PieceObj[CurSt],OplossingObj.Max,0,Rot);

        if rot=0 then
        begin
          {Controleer of gelijk aan een vorig stuk}
          for StTel := 1 to pred(CurSt) do
          begin
            for tel := 0 to 23 do
              if Rotations[0].CheckEqual(StukInfo[StTel].Rotations[Tel]) then
              begin
                AddInfo('Piece '+IntToStr(CurSt)+' is the same as piece '+IntToStr(StTel)+' information copied');

                StukInfo[CurSt].StukIndex := StTel;
                inc(StukInfo[StTel].PieceCount);
                FreeAndNil(Rotations[0]);
                BlockCount    := StukInfo[StTel].BlockCount;
                Rotations     := StukInfo[StTel].Rotations;
                PlacementInfo := StukInfo[StTel].PlacementInfo;
                break;
              end;

            {Gelijk stukje gevonden dan kappen}
            if StukInfo[CurSt].StukIndex <> CurSt then
              break;
          end;
          {Gelijk stukje gevonden dan kappen}
          if StukInfo[CurSt].StukIndex <> CurSt then
            break;
        end
        else
        begin
          {Controleer of gelijk aan een vorige rotatie}
          for tel := 0 to pred(rot) do
            if Assigned(Rotations[Tel]) then
              if Rotations[Rot].CheckEqual(Rotations[Tel]) then
              begin
                FreeAndNil(Rotations[rot]);
                break;
              end;
        end;
      end;

      //moeten we placementinfo nog aanmaken of istie al gekopieerd
      if StukInfo[CurSt].StukIndex=CurSt then
      begin
        new(PlacementInfo);
        PieceCount := 1;

        fillchar(PlacementInfo^,SizeOf(PlacementInfo^),0);
        if ThePuzzle.SolveAnalyzed and (ThePuzzle.PiecePlacements[CurSt].PiecePlacementList <> nil) then
          system.move(ThePuzzle.PiecePlacements[CurSt].PiecePlacementList^,PlacementInfo^,SizeOf(PlacementInfo^))
        else
          for rot := 0 to 23 do
          begin
            if not Assigned(Rotations[rot]) then
              continue;

            if AbortSolver then
              exit;

            {Bekijk oftie in de puzzel oplossing past}
            for Z := 0 to (OplossingObj.Max.Z-Rotations[rot].Max.Z) do
              for Y := 0 to (OplossingObj.Max.Y-Rotations[rot].Max.Y) do
                for X := 0 to (OplossingObj.Max.X-Rotations[rot].Max.X) do
                begin
                  SC.X := X;
                  SC.Y := Y;
                  SC.Z := Z;
                  if Rotations[rot].PastInOplossing(OplossingObj,GetDataPos(OplossingObj.Max,Sc)) then
                  begin
                    if PlacementInfo.PlacementCount < MaxMogOffsets then
                    begin
                      inc(PlacementInfo.PlacementCount);
                      PlacementInfo.Placements[PlacementInfo.PlacementCount].Offset   := GetDataPos(OplossingObj.Max,Sc);
                      PlacementInfo.Placements[PlacementInfo.PlacementCount].Rotation := Rot;
                    end
                    else
                    begin
                      ShowMessage('Maxmimum number of piece placements reached');
                      exit;
                    end;
                  end;
                end;
          end;
        for rot := 0 to 23 do
          if Assigned(Rotations[rot]) then
            if BlockCount < Rotations[rot].OffsetCount then
              BlockCount := Rotations[rot].OffsetCount;
      end;


      inc(StukTotalBlokCount,BlockCount);

      if PlacementInfo.PlacementCount=0 then
      begin
        AddInfo('Piece '+IntToStr(CurSt)+' does not fit in the result!');
        ShowMessage('Piece '+IntToStr(CurSt)+' does not fit in the result!');
        exit;
      end;

      GetMem(GO.Offsets,BlockCount*SizeOf(TPuzzleOffset));
      GetMem(GO.XYZ,    BlockCount*SizeOf(TInt3D       ));
    end;
  end;

  EmptyRoomInPuzzle := OplBlokCount-StukTotalBlokCount;
  if EmptyRoomInPuzzle=0 then
    AddInfo('Completly filled puzzle')
  else
    if EmptyRoomInPuzzle>0 then
      AddInfo('Empty blocks in puzzle: '+IntToStr(OplBlokCount-StukTotalBlokCount))
    else
    begin
      AddInfo('There are more blocks in the pieces then in the result!');
      ShowMessage('There are more blocks in the pieces then in the result!');
      exit;
    end;

  {Even zoeken naar alles wat nog gevuld kan worden uit deze positie}
  if not ThePuzzle.SolveAnalyzed then
  begin
    for CurSt := 1 to ThePuzzle.PieceCount do
    begin
      ShowInfo('Optimizing placements for piece '+IntToStr(CurSt));
      with StukInfo[CurSt] do
      if PieceCount>0 then
      begin
        for Tel := PlacementInfo.PlacementCount downto 1 do
        begin
          if PlacementInfo.Placements[Tel].Rotation<>255 then
          begin
            if AbortSolver then
              exit;
            LeegOplossing;
            Rotations[PlacementInfo.Placements[Tel].Rotation].PlaatsInOplossing(
                     OplossingObj,
                     PlacementInfo.Placements[Tel].Offset,
                     CurSt                                      );

            if not ControleerVulling(CurSt) then
              PlacementInfo.Placements[Tel].Rotation := 255;
          end;

          if PlacementInfo.Placements[Tel].Rotation=255 then
          begin
            if Tel<PlacementInfo.PlacementCount then
              move(PlacementInfo.Placements[Tel+1],PlacementInfo.Placements[Tel],SizeOf(PlacementInfo.Placements[Tel])*(PlacementInfo.PlacementCount-Tel));
            dec(PlacementInfo.PlacementCount);
            if PlacementInfo.PlacementCount=0 then
            begin
              ShowMessage('This puzzle can''t be solved because the pieces do not fit together or can''t get the edges filled!');
              exit;
            end;
          end;
        end;
        AddInfo('Piece: '+leftpad(IntToStr(CurSt),2)+
                ' blocks:'+leftpad(IntToStr(BlockCount),3)+
                ' positions:'+leftpad(IntToStr(PlacementInfo.PlacementCount),3));
      end;
    end;

    //Ok nu de placements copieren en zeggen dat we se gelezen hebben
    for CurSt := 1 to ThePuzzle.PieceCount do
      if StukInfo[CurSt].StukIndex=CurSt then
      begin
        new(ThePuzzle.PiecePlacements[CurSt].PiecePlacementList);
        move(               StukInfo[CurSt].PlacementInfo^,
             ThePuzzle.PiecePlacements[CurSt].PiecePlacementList^,
             SizeOf(ThePuzzle.PiecePlacements[CurSt].PiecePlacementList^));
      end;
    ThePuzzle.SolveAnalyzed := true;
  end;

  ShowInfo('Sorting pieces and removing symetry of first piece');
  ScanSymetryAndSortPieces;

  ShowInfo('Analyzing finished');
  ScanPuzzelStukjes := true;
  PiecesAnalyzed := true;
end;


(****************************************************************************************************)
(***********************************            *****************************************************)
(*********************************** ASSEMBLING *****************************************************)
(***********************************            *****************************************************)
(****************************************************************************************************)

type
  PFixedBitIndex = ^TFixedBitIndex;
  TFixedBitIndex = packed Array[0..PuzzelMaxDataSize-1] of record
    Count  : integer;
    BitPtr : PPieceBitInfo;
  end;
  PFixedBitPointers = ^TFixedBitPointers;
  TFixedBitPointers = packed Array[1..MaxMogOffsets*PuzzelMaxDataSize] of PPieceBitInfo;
var
  FixedBitIndex          : PFixedBitIndex;
  FixedBitPointers       : PFixedBitPointers;

  TotalFixedBitCacheSize : integer;
  NrOfBits               : integer;

type
  TSolPieceOffsets = packed array[0..MaxStukjes] of PAllPieceBits;
const
  SolOffsetDif01 = SizeOf(TSolPieceOffsets);
var {moet op datasegment vanwege ASM}
  AllPieceBitsBuffer : pointer;
  AllPieceCounts     : Packed array[1..MaxStukjes] of integer;
  SolutionBitInfo    : Packed array[1..MaxStukjes] of PPieceBitInfo;

  SolutionBits     : TPiecePlaceBits;
  FillerBits       : TPiecePlaceBits;
//  FillerBits2      : TPiecePlaceBits;
  PreFillerBits    : TPiecePlaceBits;
//  PieceCount       : integer;
  RecurseCount     : integer;
  SolPieceBits     : packed array[0..1] of TSolPieceOffsets;
  NrOfBitCardinals : integer;
  PiecesLeft       : integer;

//  ASMPieceFits     : boolean;
  ScanCount        : integer;
  PlaceCount       : integer;
  PieceSetBits     : TPieceSetBits;
  PieceSetMasks    : packed array[0..MaxStukjes] of TPieceSetBits;

  RecurseCountForFixedBit : packed array[0..MaxStukjes] of byte;
  FixedBitNr       : integer;

procedure SetBit(P : pointer; Index: Integer; Value: Boolean); assembler;
asm
        MOV     EAX,P
        OR      Value,Value
        JZ      @@2
        BTS     [EAX],Index
        RET
@@2:    BTR     [EAX],Index
end;

function GetBit(P : pointer; Index: Integer): Boolean; assembler;
asm
        MOV     EAX,P
        BT      [EAX],Index
        SBB     EAX,EAX
        AND     EAX,1
end;

procedure TPuzzleSolver.CreateViewableAssemblie(SetAsSolution : boolean);
var
  Teller  : integer;
  MoNr    : integer;
  PieceNr : integer;
  PieceCounts  : Packed array[1..MaxStukjes] of integer;
begin
  LeegOplossing;
  fillchar(PieceCounts,SizeOf(PieceCounts),0);
  for teller := RecurseCount downto 1 do
  begin
    {Aan de hand van de pointer de echte positie achterhalen}
    if not PuzzleData.Options.ScanForPlacement then
      SolutionBitInfo[Teller] := @SolPieceBits[RecurseCountForFixedBit[Teller],Teller]^.PlacementInfo[Stats.RecurseProgress[Teller]]^;
    with SolutionBitInfo[Teller]^ do
    begin
      MoNr    := PlaceNr;
      PieceNr := FromPieceNr+PieceCounts[FromPieceNr];
      inc(PieceCounts[FromPieceNr]);
    end;
    if SetAsSolution then
    begin
      with OplossingPos[SortPieces[PieceNr]^.Kleur] do
      begin
        Rotation := SortPieces[PieceNr]^.PlacementInfo.Placements[MoNr].Rotation;
        Offset   := SortPieces[PieceNr]^.PlacementInfo.Placements[MoNr].Offset;
        with SortPieces[PieceNr]^ do
          Rotations[Rotation].PlaatsInOplossing(OplossingObj,Offset,Kleur);
      end;
    end
    else
      with SortPieces[PieceNr]^ do
       Rotations[PlacementInfo.Placements[MoNr].Rotation].PlaatsInOplossing(
                                OplossingObj,
                                PlacementInfo.Placements[MoNr].Offset,
                                Kleur);
  end;
end;

procedure TPuzzleSolver.DoeOplossing;

   procedure AddSollution;
   begin
     if not ThePuzzle.Options.SaveSolutions  then
       inc(Stats.OplossingenUitelkaar)
     else
       if     ThePuzzle.Options.AllowDoubles  or
          not ThePuzzle.SolveSolutions.CheckIfAlreadyInSolutions(OplossingObj) then
       begin
         inc(Stats.OplossingenUitelkaar);
         ThePuzzle.SolveSolutions.Add(OplossingPos,OplossingObj,OplPos);
       end;
   end;

begin
  inc(Stats.OplossingenInElkaar);
  CreateViewableAssemblie(true);
  begin
    if ThePuzzle.Options.Disassemble then
    begin
      SolveAction := saDisassembling;
      ShowInfo('Disassembling');
      if CreateDisassembly(OplossingPos) then
        AddSollution;
      ShowInfo('Assembling');
      SolveAction := saAssembling;
    end
    else
    begin
      OplPos.OplCount := 0;
      AddSollution;
    end;
  end;
end;

procedure TPuzzleSolver.ZetEmMaarInElkaar;
type
  PCardinal = ^Cardinal;

  procedure CreateAllPieceBits;
  var
    PieceNr  : integer;
    MoNr     : integer;
    TmpMo    : PPiecePlacement;
    TmpBC    : integer;
    Tel      : integer;
    TmpBA    : PPieceBitInfo;
    TotalPiecePlacements : integer;
//    SearchTel : integer;
    PlacementSortInfo : array[1..MaxMogOffsets*MaxStukjes] of integer;

    SortOffsetBits : array[0..PuzzelMaxDataSize] of integer;
    MaxX2Y2        : Integer;
    BitNr          : integer;
    FixedBitCacheCounter : integer;

    function GetSortVal(C : TInt3D) : integer;
    begin
      Result := GetDataPos(PuzzleData.ResultObj.Max,C);
{      Inc3D(C,C);
      Dec3D(C,PuzzleData.ResultObj.Max);}

{      with C do
        Result := -X*X-Y*Y-Z*MaxX2Y2;}
{      with C do
        Result := (X*X+Y*Y+Z*Z);}

{      with C do
        Result := X+(Y*(((X and 1)*2)-1)+(Z*PuzzleData.ResultObj.Max.Y))*PuzzleData.ResultObj.Max.X;}
    end;

    procedure CountBitsAndCreateSortBitList;
    var
      Tel        : integer;
      Tel2       : integer;
      Sorter     : array[1..PuzzelMaxDataSize] of record
                     SortVal : integer;
                     Offset  : integer;
                   end;
//      XYZ        : TInt3D;
      NewOffset  : integer;
      NewSortVal : integer;
      InsertPos  : integer;
    begin
      with PuzzleData.ResultObj.Max do
        MaxX2Y2 := X*X+Y*Y;
      fillchar(SortOffsetBits,SizeOf(SortOffsetBits),0);
      for tel := 1 to OplBlokCount do
      begin
        NewOffset := OplOffsets^[tel];
        NewSortVal := GetSortVal(GetXYZFromDataPos(PuzzleData.ResultObj.Max,NewOffset));

        InsertPos := Tel;
        for Tel2 := 1 to Tel-1 do
          if Sorter[Tel2].SortVal>=NewSortVal then
          begin
            InsertPos := Tel2;
            break;
          end;

        if InsertPos<Tel then
          move(Sorter[InsertPos],
               Sorter[InsertPos+1],
               (Tel-InsertPos)*SizeOf(Sorter[1]));

        Sorter[InsertPos].SortVal := NewSortVal;
        Sorter[InsertPos].Offset  := NewOffset;
      end;

      NrOfBits := 0;
      for tel := 1 to OplBlokCount do
      begin
        SortOffsetBits[Sorter[tel].Offset] := NrOfBits;
        inc(NrOfBits);
      end;
    end;

    procedure AddPiecePlacementPtr(NewBA : PPieceBitInfo; XYZ,Max : TInt3D);
    var
      SearchTel       : integer;
{      NewHitCount     : integer;
      HighestHitCount : integer;}
      BestIndex       : integer;
//      BitLenInCards   : integer;
      NewOffs         : integer;

    begin
{      Inc3D(XYZ,XYZ);
      Inc3D(XYZ,Max);}
      dec(XYZ.X,Max.X div 2);
      dec(XYZ.Y,Max.Y div 2);
      dec(XYZ.Z,Max.Z div 2);
      NewOffs := GetSortVal(XYZ);

      BestIndex := TotalPiecePlacements+1;

      if PuzzleData.Options.ScanForPlacement then
      begin
//        BitLenInCards := NrOfBitBytes div 4;
        for SearchTel := 1 to TotalPiecePlacements do
          if NewOffs>PlacementSortInfo[SearchTel] then
          begin
            BestIndex := SearchTel;
            break;
          end;
      end;

      inc(TotalPiecePlacements);
      if BestIndex<TotalPiecePlacements then
      begin
        move(AllPieceBits^.PlacementInfo[BestIndex],
             AllPieceBits^.PlacementInfo[BestIndex+1],
             (TotalPiecePlacements-BestIndex)*SizeOf(AllPieceBits^.PlacementInfo[1]));
        move(PlacementSortInfo[BestIndex],
             PlacementSortInfo[BestIndex+1],
             (TotalPiecePlacements-BestIndex)*SizeOf(PlacementSortInfo[1]));
      end;
      PlacementSortInfo[BestIndex] := NewOffs;
      AllPieceBits^.PlacementInfo[BestIndex] := NewBA;
    end;

  begin
    CountBitsAndCreateSortBitList;

    NrOfBitBytes := ((NrOfBits{+PuzzleData.PieceCount}+31) div 32)*4;

    TotalPiecePlacements   := 0;
    TotalFixedBitCacheSize := 0;
    for PieceNr := 1 to PuzzleData.PieceCount do
      if SortPieces[PieceNr]^.PieceCount>0 then
      begin
        inc(TotalPiecePlacements,  SortPieces[PieceNr]^.PlacementInfo.PlacementCount);
        inc(TotalFixedBitCacheSize,SortPieces[PieceNr]^.PlacementInfo.PlacementCount*SortPieces[PieceNr]^.BlockCount);
      end;

    GetMem(AllPieceBitsBuffer,    TotalPiecePlacements*(NrOfBitBytes+4));   {Geheugen voor al de bits}
    fillchar(AllPieceBitsBuffer^, TotalPiecePlacements*(NrOfBitBytes+4),0); {Geheugen voor al de bits op 0}
    GetMem(AllPieceBits,          TotalPiecePlacements*4+4);                {Geheugen voor pointer array}
    AllPieceBits^.PlacementCount := TotalPiecePlacements;
    TmpBA := AllPieceBitsBuffer;
    AddInfo(Format('Memory used for bit compare %.0n',[TotalPiecePlacements*(NrOfBitBytes+8)+4.0]));

    if PuzzleData.Options.ScanForPlacement then
    begin
      GetMem(  FixedBitIndex,    NrOfBits              *SizeOf(FixedBitIndex[1]   ));
      fillchar(FixedBitIndex^,   NrOfBits              *SizeOf(FixedBitIndex[1]   ),0);
      GetMem(  FixedBitPointers, TotalFixedBitCacheSize*SizeOf(FixedBitPointers[1]));
      fillchar(FixedBitPointers^,TotalFixedBitCacheSize*SizeOf(FixedBitPointers[1]),0);
      AddInfo(Format('Memory used for fixed bit index %.0n',[NrOfBits*SizeOf(FixedBitIndex[1])*1.0]));
      AddInfo(Format('Memory used for fixed bit pointers %.0n',[TotalFixedBitCacheSize*SizeOf(FixedBitPointers[1])*1.0]));
    end;

    TotalPiecePlacements := 0;
    for PieceNr := 1 to PuzzleData.PieceCount do
      if SortPieces[PieceNr]^.PieceCount>0 then
      begin
        AllPieceCounts[PieceNr] := SortPieces[PieceNr]^.PieceCount;
        TmpMO := @SortPieces[PieceNr]^.PlacementInfo.Placements;
        TmpBC :=  SortPieces[PieceNr]^.BlockCount;
        for MoNr := 1 to SortPieces[PieceNr]^.PlacementInfo.PlacementCount do
        begin
          TmpBA^.FromPieceNr := PieceNr;
          TmpBA^.PlaceNr     := MoNr;

//          SetBit(@TmpBA^.BitData,PieceNr-1,true); //Bit zetten voor stuknr
          for tel := 1 to TmpBC do
          begin
            BitNr := SortOffsetBits[TmpMo^.Offset+
                                    SortPieces[PieceNr]^.
                                    Rotations[TmpMo^.Rotation].
                                    Offsets[tel]];
            SetBit(@TmpBA^.BitData,BitNr,true);
          end;

          AddPiecePlacementPtr(TmpBA,
                               GetXYZFromDataPos(PuzzleData.ResultObj.Max,TmpMo^.Offset),
                               SortPieces[PieceNr]^.Rotations[TmpMo^.Rotation].Max);

          inc(integer(TmpMO),SizeOf(TPiecePlacement));  {Naar de volgende positie}
          inc(integer(TmpBA),4+NrOfBitBytes);
        end;
      end;

    {Bits van solution zetten die niet in de puzzel resultaat zitten}
    fillchar(SolutionBits,SizeOf(SolutionBits),$FF);
    for tel := 1 to OplBlokCount do
      SetBit(@SolutionBits,SortOffsetBits[OplOffsets^[tel]]{+PuzzleData.PieceCount},false);

    if (EmptyRoomInPuzzle<>0) then
    begin
      fillchar(PreFillerBits,SizeOf(PreFillerBits),$FF);
      if ThePuzzle.Options.OmtrekGesloten then
        {Masker maken waar alleen de randen niet gezet zijn zodat deze verplicht gevuld moeten zijn}
        for tel := 1 to OplRandBlokCount do
          SetBit(@PreFillerBits,
                 SortOffsetBits[OplRandOffsets^[tel]{+PuzzleData.PieceCount}],
                 false);
      {Stukjes moeten altijd gevuld zijn}
//      for tel := 1 to PuzzleData.PieceCount do //Alle stuk bits moeten er altijd inzitten
//        SetBit(@PreFillerBits,Tel-1,false);
    end
    else
      {Alles moet gevuld zijn}
      fillchar(PreFillerBits,SizeOf(PreFillerBits),0);

    fillchar(PieceSetMasks,SizeOf(PieceSetMasks),$FF);
    for tel := 1 to PuzzleData.PieceCount do //Alle stuk bits moeten er altijd inzitten
      if SortPieces[Tel]^.PieceCount>0 then
        SetBit(@PieceSetMasks[0],Tel,false);

    FixedBitCacheCounter := 0;
    if PuzzleData.Options.ScanForPlacement then
      for BitNr := 0 to NrOfBits-1 do
        for tel := 1 to TotalPiecePlacements do
        begin
          if GetBit(@AllPieceBits^.PlacementInfo[Tel].BitData,BitNr) then
          begin
            inc(FixedBitCacheCounter);
            FixedBitPointers[FixedBitCacheCounter] := AllPieceBits^.PlacementInfo[Tel];
            with FixedBitIndex[BitNr] do
            begin
              if Count=0 then
                BitPtr := @FixedBitPointers[FixedBitCacheCounter];
              inc(Count);
            end;
          end;
        end;
  end;

  procedure DestroyAllPieceBits;
  var
    PlaceCount : integer;
  begin
//    {!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!} Exit; {Der uit vanwege test in solveframe}
    if AllPieceBits<>nil then
    begin
      PlaceCount := AllPieceBits^.PlacementCount;
      FreeMem(AllPieceBitsBuffer,PlaceCount*(NrOfBitBytes+4));
      FreeMem(AllPieceBits,      PlaceCount*4+4             ); {Geheugen voor al de bits}
      AllPieceBits := nil;
    end;
  end;

  function CheckSymetry(CurSt            : byte;
                        PiecePlacementNr : TPiecePlacementNr) : boolean;
  begin
    with SortPieces[CurSt]^ do
      Result := RotatieOplossingSym[PlacementInfo.Placements[PiecePlacementNr].Rotation];
  end;

  function CreateNextLevelSolutions(DoFixedBitSolve     : boolean;
                                    CurrentPieceBitsPtr : pointer;
                                    PieceSetMaskPtr     : pointer;
                                    RemovePieceNr       : word;
                                    CopyFrom            : integer) : boolean;
  var
    CounterPtr          : pointer;
    PlaceCounterPtr     : pointer;
//    CurrentPiecePtr     : pointer;
  begin
    Result := true;
    asm
      pushad

      xor  AL,AL
      cmp  DoFixedBitSolve,AL
      je   @@NoFixedBit

      mov  ESI,Offset PreFillerBits
      mov  EDI,Offset SolutionBits
      xor  EDX,EDX
      mov  ECX,NrOfBitCardinals
@@SearchForEmptyBit:
        mov  EAX,dword ptr [ESI+EDX] //Haal een cardinal uit de oplossing
        OR   EAX,dword ptr [EDI+EDX] //Vergelijk deze met het stukje
        add  edx,4                   //Naar de volgende cardinal
        not  EAX
        bsf  EAX,EAX
      loopz @@SearchForEmptyBit
      jz @@NoEmptyBitFound

      sub   EDX,4
      SHL   EDX,3
      add   EAX,EDX
      mov   FixedBitNr,EAX

      jmp   @@EmptyBitFound
@@NoFixedBit:
@@NoEmptyBitFound:

      mov   FixedBitNr,-1
@@EmptyBitFound:

      // Eerst de filler op 0 zetten
      mov  EDI,Offset FillerBits
      mov  ECX,NrOfBitCardinals
      xor  EAX,EAX
      rep  stosd

      //Het stuk wat verwijderd wordt is voorgoed geplaatst en hoeft dus niet
      //meer opnieuw geplaatst te worden
      mov  ESI,PieceSetMaskPtr  //Dus zet het bijbehorende bitje in de piecesetbits
      mov  EDI,ESI
      mov  EBX,NrOfPieceSetCardinals  //Kopieer de vorige mask
      mov  ECX,EBX
      shl  ebx,2
      sub  ESI,EBX
      rep  movsd
      mov  AX,RemovePieceNr
      BTS  [ESI],AX

      //Piece set masker kopieren naar PieceSetBits
      //Voor Controle of alle stukjes nog vertegenwoordigd zijn in de nieuwe array
      //Het masker bevat de al geplaatste en niet aanwezige stukken
      mov  ESI,PieceSetMaskPtr
      mov  EDI,Offset PieceSetBits
      mov  ECX,NrOfPieceSetCardinals
      rep  movsd

      //Pointer naar eerste stuk info ophalen
      mov  EAX,CurrentPieceBitsPtr

      mov  EBX,dword ptr [EAX-4] //EBX en EDX worden pointer arrays eerste word is counter
      mov  EDX,dword ptr [EAX  ] //Pointer naar huidige recursie
      mov  ESI,dword ptr [EAX+SolOffsetDif01] {SizeOf(TSolPieceOffsets)} //EBX en EDX worden pointer arrays eerste word is counter

      mov  ECX,[EBX]       //Aantal pointers in ECX
      or   ECX,ECX
      jz   @@ZeroFailure
      mov  CounterPtr,EDX // bewaar een pointer naar deze nieuwe counter
      mov  PlaceCounterPtr,ESI // bewaar een pointer naar deze nieuwe counter

      add  EBX,4        // Op naar de bitpointers

      mov  EAX,CopyFrom
      cmp  EAX,0
      je   @@GeenCopyFrom
      //De eerste keer dingen overslaan als dat moet ivm met gelijke stukjes in de puzzel
      sub  ECX,EAX
      jz   @@ZeroFailure
      shl  EAX,2
      add  EBX,EAX
      mov  CopyFrom,0
@@GeenCopyFrom:

      xor  EAX,EAX
      mov  [EDX],EAX   // Nieuwe counters op 0 zetten
      mov  [ESI],EAX   // Nieuwe counters op 0 zetten

      add  EDX,4  //Op naar de pointers voor de bitmaps
      add  ESI,4  //Op naar de pointers voor de bitmaps

      add  ScanCount,ECX
@@PiecePlaceLoop: // for MoNr := 1 to CurrentPieceBits^.PlacementCount do
        push ECX
        push EDX
        push ESI

        mov  EDI,[EBX] //Haal een pointer naar een bitmask op
        ADD  EBX,4

        mov  AX,word ptr [EDI]  //Dit stuk moeten we verwijderen
        cmp  AX,RemovePieceNr
        je   @@NoFit

        add  EDI,4  //op naar de bitmask op

        //Controleer of deze bitmask in de oplossing past
        mov  ESI,Offset SolutionBits
        mov  ECX,NrOfBitCardinals
        xor  EDX,EDX
@@TestPieceLoop:
          mov  EAX,dword ptr [ESI+EDX] //Haal een cardinal uit de oplossing
          and  EAX,dword ptr [EDI+EDX] //Vergelijk deze met het stukje
          jnz  @@NoFit                 //Ongelijk aan nul is overeenkomst in bits
          add  edx,4                   //Naar de volgende cardinal
        loop @@TestPieceLoop

        //Set deze oplossing in de filler
        mov  ESI,Offset FillerBits   //Filler erbij halen
        mov  ECX,NrOfBitCardinals
        xor  EDX,EDX
@@AddPieceLoop:
          mov  EAX,dword ptr [EDI+EDX]  //Haal een cardinal van het stukje op
          or   dword ptr [ESI+EDX],EAX  //Gooi deze in de filler
          add  edx,4                    //Naar de volgende cardinal
        loop @@AddPieceLoop

        cmp  FixedBitNr,-1
        je   @@NoFixedBitCopy

        mov  EAX,FixedBitNr
        BT   [EDI],EAX
        jnc  @@NoFixedBitCopy

        pop  ESI

        SUB  EDI,4 //Terug naar de goede pointer

        //Counter ophogen voor deze pointerlijst
        mov  EAX,PlaceCounterPtr
        inc  dword ptr [EAX]

        //Pointer toevoegen
        mov  [ESI],EDI
        ADD  ESI,4

        mov  AX,word ptr [EDI]  //Dit stuk zit er in ieder geval in
        lea  EDX,PieceSetBits  //Dus zet het bijbehorende bitje in de piecesetbits
//        mov  EDX,dword ptr PieceSetBits  //Dus zet het bijbehorende bitje in de piecesetbits
        BTS  [EDX],AX

        jmp  @@NOCopyForThisPiece

@@NoFixedBitCopy:

        pop  ESI

        SUB  EDI,4 //Terug naar de goede pointer

        mov  AX,word ptr [EDI]  //Dit stuk zit er in ieder geval in
        lea  EDX,PieceSetBits  //Dus zet het bijbehorende bitje in de piecesetbits
//        mov  EDX,dword ptr PieceSetBits  //Dus zet het bijbehorende bitje in de piecesetbits
        BTS  [EDX],AX

        pop  EDX

        //Kopieer de pointer voor de volgende recursie, dan mag ie weer meedoen
        //Counter ophogen voor deze pointerlijst
        mov  EAX,CounterPtr
        inc  dword ptr [EAX]

        //Pointer toevoegen
        mov  [EDX],EDI
        ADD  EDX,4

        pop  ECX

        dec  CX
      jnz @@PiecePlaceLoop
//      loop @@PiecePlaceLoop
      jmp  @@PieceFinishedLoop

@@NoFit:  //Hij past niet
        pop  ESI
@@NOCopyForThisPiece:
        pop  EDX
        pop  ECX

        dec  CX
      jnz @@PiecePlaceLoop
//      loop @@PiecePlaceLoop
@@PieceFinishedLoop:

      //Als de counter op 0 staat hebben we nix te doen
//      mov  EAX,CounterPtr
//      mov  EAX,[EAX]
//      or   EAX,EAX
//      jz   @@ZeroFailure

      // Set de solution ook in de filler
      mov  ECX,NrOfBitCardinals
      LEA  EDI,SolutionBits
      LEA  ESI,FillerBits
      LEA  EBX,PreFillerBits  //Hier staan alle bits in behalve de omtrek of geen bits in bij een gesloten puzzel
//      mov  EDI,dword ptr SolutionBits
//      mov  ESI,dword ptr FillerBits
//      mov  EBX,dword ptr PreFillerBits  //Hier staan alle bits in behalve de omtrek of geen bits in bij een gesloten puzzel
      xor  EDX,EDX
@@AddSolutionLoop:
        mov  EAX,dword ptr [EDI+EDX]
        or   EAX,dword ptr [EBX+EDX]
        or   EAX,dword ptr [ESI+EDX]
        cmp  EAX,$FFFFFFFF
        jne  @@NOFillFailure

        add  EDX,4
      loop @@AddSolutionLoop

      // Controleer of alle stukjes nog vertegenwoordigd zijn in de nieuwe array
      mov  ECX,NrOfPieceSetCardinals
      LEA  ESI,PieceSetBits
//      mov  ESI,dword ptr PieceSetBits
      mov  EAX,$FFFFFFFF
//      rep  CMP dword ptr [ESI],EAX
//      jne  @@NOFillFailure

@@CheckPieceSet:
        cmp  dword ptr [ESI],EAX
        jne  @@NOFillFailure
        add  ESI,4
      loop @@CheckPieceSet

      jmp  @@OK

@@ZeroFailure:
//      pop  ECX
//      pop  EAX
@@NOFillFailure:
      mov  Result,0
@@OK:
      popad
    end;
  end;

  procedure DoScan(RemovePieceNr,CopyFrom : integer);
  var
    MoNr                   : integer;
    CurrentPieceInfoPtrPtr : ^PPieceBitInfo;
    CurrentPieceBitsPtr    : PAllPieceBits;
    PiecePlaceBits         : PPiecePlaceBits;
    CountTo                : integer;
    CountFrom              : integer;
    PieceSetMaskPtr        : pointer;
    PlacingForFixedBit     : boolean;
    PLeft                  : integer;
  begin
    PLeft := PuzzleData.PieceCount-RecurseCount;
    PiecesLeft := PLeft;
    if RemovePieceNr<>0 then
      if AllPieceCounts[RemovePieceNr]>0 then
        RemovePieceNr := 0;

    PieceSetMaskPtr := @PieceSetMasks[RecurseCount];
    if not CreateNextLevelSolutions(PuzzleData.Options.ScanForPlacement,
                                    @SolPieceBits[0,RecurseCount],
                                    PieceSetMaskPtr,
                                    RemovePieceNr,
                                    CopyFrom            ) then
    begin
      inc(Stats.TotalPieceChecked,ScanCount);
      inc(Stats.TotalPieceBackTrack);
      ScanCount := 0;
      Stats.RecurseProgress[RecurseCount] := 1;
      exit;
    end;

    PlacingForFixedBit := FixedBitNr<>-1;{SolPieceBits[1,RecurseCount]^.PlacementCount<>0;}
    if PlacingForFixedBit then
    begin
      RecurseCountForFixedBit[RecurseCount] := 1;
      CurrentPieceBitsPtr := SolPieceBits[1,RecurseCount]
    end
    else
    begin
      RecurseCountForFixedBit[RecurseCount] := 0;
      CurrentPieceBitsPtr := SolPieceBits[0,RecurseCount];
    end;

    CountTo   := CurrentPieceBitsPtr^.PlacementCount;
    if CountTo=0 then
    begin
      Stats.RecurseProgress[RecurseCount] := 1;
      exit;
    end;
    CountFrom := Stats.RecurseProgress[RecurseCount];

    if AbortSolver then
      exit;
    Stats.RecurseProgress[RecurseCount] := 0;

    if not PlacingForFixedBit then {Alle stukjes moeten er nog in zitten}
    begin
      CurrentPieceInfoPtrPtr := @CurrentPieceBitsPtr^.PlacementInfo[CountTo];
      asm
        push ESI
        push EDI
        push EBX

        //Piece set masker kopieren naar PieceSetBits
        //Voor Controle of alle stukjes nog vertegenwoordigd zijgfn in de nieuwe array
        //Het masker bevat de al geplaatste en niet aanwezige stukken
        mov  ESI,PieceSetMaskPtr
        mov  EDI,Offset PieceSetBits
        mov  ECX,NrOfPieceSetCardinals
        rep  movsd

        mov EBX,CurrentPieceInfoPtrPtr

        @@PieceScanLoop:
          mov  EDI,[EBX] //Haal een pointer naar een bitmask op

          mov  AX,word ptr [EDI]
          lea  EDX,PieceSetBits  //Zet het bijbehorende bitje in de piecesetbits
//          mov  EDX,dword ptr PieceSetBits  //Zet het bijbehorende bitje in de piecesetbits
          BTS  [EDX],AX

          SUB  EBX,4

          // Controleer of alle stukjes al vertegenwoordigd zijn in de nieuwe array
          mov  ECX,NrOfPieceSetCardinals
          LEA  ESI,PieceSetBits
//          mov  ESI,dword ptr PieceSetBits
          mov  EAX,$FFFFFFFF
          @@CheckPieceSet:
            cmp  dword ptr [ESI],EAX
            jne  @@StillNoFill
            add  ESI,4
          loop @@CheckPieceSet
        jmp  @@Finished

        @@StillNoFill:
          dec CountTo
        jnz @@PieceScanLoop
      @@Finished:

        pop EBX
        pop EDI
        pop ESI
      end;
    end;

    Stats.RecurseCountTo[RecurseCount] := CountTo;
    inc(Stats.TotalPieceChecked,ScanCount);
    inc(Stats.TotalPieceFit    ,CountTo-CountFrom+1);
    ScanCount := 0;
    CurrentPieceInfoPtrPtr := @CurrentPieceBitsPtr^.PlacementInfo[CountFrom];
    for MoNr := CountFrom to CountTo do
    begin
      if AbortSolver then
        exit;

      Stats.RecurseProgress[RecurseCount] := MoNr;

      if PLeft=0 then {Oplossing Gevonden?}
      begin
        if TrackAssembling then
          UpdateTracker;
        DoeOplossing;
      end
      else
      begin
        PiecePlaceBits := @CurrentPieceInfoPtrPtr^^.BitData;
        asm
          push EDI
          push EBX
          //Set dit stuk in de oplossing
          mov  EDI,Offset SolutionBits
          mov  EBX,PiecePlaceBits
          mov  ECX,NrOfBitCardinals
          xor  EDX,EDX
@@AddPieceLoop:
            mov  EAX,dword ptr [EBX+EDX]  //Haal een cardinal van het stukje op
            or   dword ptr [EDI+EDX],EAX  //Gooi deze in de filler
            add  edx,4                    //Naar de volgende cardinal
          loop @@AddPieceLoop
          pop EBX
          pop EDI
        end;

        if TrackAssembling then
          UpdateTracker;

        inc(RecurseCount);
        RemovePieceNr := CurrentPieceInfoPtrPtr^^.FromPieceNr;
        dec(AllPieceCounts[RemovePieceNr]);
        if PlacingForFixedBit then
          DoScan(RemovePieceNr,0)
        else
          DoScan(RemovePieceNr,MoNr);
        inc(AllPieceCounts[RemovePieceNr]);

        dec(RecurseCount);

        asm
          push EDI
          push EBX
          //Set dit stuk in de oplossing
          mov  EDI,Offset SolutionBits
          mov  EBX,PiecePlaceBits
          mov  ECX,NrOfBitCardinals
          xor  EDX,EDX
@@RemovePieceLoop:
            mov  EAX,dword ptr [EBX+EDX]  //Haal een cardinal van het stukje op
            not  EAX
            and  dword ptr [EDI+EDX],EAX  //Gooi deze in de filler
            add  edx,4                    //Naar de volgende cardinal
          loop @@RemovePieceLoop
          pop EBX
          pop EDI
        end;
      end;
      {Op naar de volgende info ptr}
      inc(longint(CurrentPieceInfoPtrPtr),4);
    end; {for}
    Stats.RecurseProgress[RecurseCount] := 1;
  end;

  procedure ScanFixedBitUpdateTracker;
  begin
    ThePuzzle.PuzzleSolver.UpdateTracker;
    inc(ThePuzzle.PuzzleSolver.Stats.TotalPieceChecked,ScanCount);
    ScanCount := 0;
    inc(ThePuzzle.PuzzleSolver.Stats.TotalPieceFit,PlaceCount);
    PlaceCount := 0;
  end;

  procedure ScanFixedBitSolutionFound;
  begin
    ScanFixedBitUpdateTracker;
    ThePuzzle.PuzzleSolver.DoeOplossing;
    inc(ThePuzzle.PuzzleSolver.Stats.TotalPieceChecked,ScanCount);
    ScanCount := 0;
  end;

  procedure SearchAndPlaceFixedBit; assembler;
  asm
    push  EDI
    push  ESI
    push  EBX

    //Zoek een vrije bit die in de prefillerbits voorkomt
//    mov  ESI,Offset PreFillerBits
    mov  EDI,Offset SolutionBits
    xor  EDX,EDX
    mov  ECX,NrOfBitCardinals
    @@SearchForEmptyBit:
//      mov  EAX,dword ptr [ESI+EDX]
      OR   EAX,dword ptr [EDI+EDX]
      add  edx,4
      not  EAX
      bsf  EAX,EAX
    loopz @@SearchForEmptyBit
    jz @@NoEmptyBitFound

    sub   EDX,4
    SHL   EDX,3
    add   EAX,EDX
  //      mov   FixedBitNr,EAX

    //Pointer naar eerste stuk info ophalen
    shl  EAX,3                    //Fixedbitnr *8
    add  EAX,dword ptr [FixedBitIndex] //En op naar het goede record

    mov  ECX,dword ptr [EAX  ] //ECX wordt de counter
    mov  EBX,dword ptr [EAX+4] //Eerste bitindex ptr

    add  ScanCount,ECX
    @@PiecePlaceLoop:
      mov  EDI,[EBX]  //Haal een pointer naar een bitmask op
      ADD  EBX,4

      push ECX
      push EBX

  //        xor  EBX,EBX
      movZx EBX,word ptr [EDI] //Haal het stuknummer op
      dec   EBX
      cmp   dword ptr [AllPieceCounts+EBX*4],0
      je    @@NoFit          //Dit stuk is al geplaatst

      add  EDI,4      //op naar de bitmask

      //Controleer of deze bitmask in de oplossing past
      mov  ESI,Offset SolutionBits
      mov  ECX,NrOfBitCardinals
      xor  EDX,EDX

      @@TestPieceLoop:
        mov  EAX,dword ptr [ESI+EDX] //Haal een cardinal uit de oplossing
        and  EAX,dword ptr [EDI+EDX] //Vergelijk deze met het stukje
        jnz  @@NoFit                 //Ongelijk aan nul is overeenkomst in bits
        add  edx,4                   //Naar de volgende cardinal
      loop @@TestPieceLoop

      //Set dit stuk in de oplossing
      mov  ECX,NrOfBitCardinals
      xor  EDX,EDX

      @@AddPieceLoop:
        mov  EAX,dword ptr [EDI+EDX]  //Haal een cardinal van het stukje op
        or   dword ptr [ESI+EDX],EAX  //Gooi deze in de filler
        add  edx,4                    //Naar de volgende cardinal
      loop @@AddPieceLoop

      dec  dword ptr [AllPieceCounts+EBX*4] //Verlaag de teller voor dit stuk
      sub  EDI,4
      mov  EAX,dword ptr [RecurseCount]
      mov  dword ptr [SolutionBitInfo+EAX*4],EDI
      add  EDI,4
      inc  RecurseCount
      inc  PlaceCount

      call SearchAndPlaceFixedBit

      dec  RecurseCount
      inc  dword ptr [AllPieceCounts+EBX*4] //Hoog de teller voor dit stuk op

      //Haal het stuk weer uit de oplossing
      mov  ESI,Offset SolutionBits
      mov  ECX,NrOfBitCardinals
      xor  EDX,EDX
      @@RemovePieceLoop:
        mov  EAX,dword ptr [EDI+EDX]  //Haal een cardinal van het stukje op
        not  EAX
        and  dword ptr [ESI+EDX],EAX
        add  edx,4                    //Naar de volgende cardinal
      loop @@RemovePieceLoop

    @@NoFit:  //Hij past niet

      pop  EBX
      pop  ECX

      dec  CX
    jnz @@PiecePlaceLoop
//    loop @@PiecePlaceLoop
      call  ScanFixedBitUpdateTracker

      pop   EBX
      pop   ESI
      pop   EDI

      call  ScanFixedBitUpdateTracker

      jmp   @@Finished

    @@NoEmptyBitFound:

      //Als we hierkomen is 't kreng gevuld en zijn we dus klaar
      call  ScanFixedBitSolutionFound

      pop   EBX
      pop   ESI
      pop   EDI
  @@Finished:
  end;

  procedure DoFixedBitScan;
  begin
    ScanCount := 0;
    PlaceCount := 0;

    SearchAndPlaceFixedBit;

    ScanFixedBitUpdateTracker;
    inc(ThePuzzle.PuzzleSolver.Stats.TotalPieceChecked,ScanCount);
    ScanCount := 0;
  end;

var
{$IFDEF TIMERS}
  lpPerformanceCount1 : TLargeInteger;
  lpPerformanceCount2 : TLargeInteger;
  lpPerformanceFreq   : TLargeInteger;
{$ENDIF}
  PieceCounter        : integer;
begin
{$IFDEF TIMERS}
  DisassemblyTime   := 0;
  AssemblyTime      := 0;
  DistanceCheckTime := 0;
  MoveCheckTime     := 0;
  QueryPerformanceCounter(lpPerformanceCount1);
{$ENDIF}

  LeegOplossing;
  ShowInfo('Assembling ');
  ScanCount := 0;
  CreateAllPieceBits;

  fillchar(SolPieceBits,SizeOf(SolPieceBits),0);

  NrOfBitCardinals := NrOfBitBytes div 4;
  RecurseCount     := 1;

  if PuzzleData.Options.ScanForPlacement then
  begin
    RecurseCount     := 0;
    DoFixedBitScan;
  end
  else
  begin
    for  PieceCounter:=0 to PuzzleData.PieceCount do
    begin
      RecurseCount := PieceCounter;
      if RecurseCount>=1 then
        if Stats.RecurseProgress[RecurseCount]=0 then
          Stats.RecurseProgress[RecurseCount] := 1;

      GetMem(SolPieceBits[0,RecurseCount],4+AllPieceBits^.PlacementCount*4);
      GetMem(SolPieceBits[1,RecurseCount],4+AllPieceBits^.PlacementCount*4);
      if RecurseCount=0 then
        move(AllPieceBits^,SolPieceBits[0,0]^,4+AllPieceBits^.PlacementCount*4)
      else
        fillchar(SolPieceBits[0,RecurseCount]^,4+AllPieceBits^.PlacementCount*4,0);
      fillchar(SolPieceBits[1,RecurseCount]^,4+AllPieceBits^.PlacementCount*4,0);
    end;

    RecurseCount     := 1;
    DoScan(0,0);

    for PieceCounter:=0 to PuzzleData.PieceCount do
    begin
      RecurseCount := PieceCounter;
      FreeMem(SolPieceBits[0,RecurseCount],AllPieceBits.PlacementCount*4);
      FreeMem(SolPieceBits[1,RecurseCount],AllPieceBits.PlacementCount*4);
      SolPieceBits[0,RecurseCount] := nil;
      SolPieceBits[1,RecurseCount] := nil;
    end;
  end;

  DestroyAllPieceBits;

  RecurseCount := 0;

  AddInfo('***************Solutions found');
  AddInfo('Fitting: '+IntToStr(Stats.OplossingenInElkaar));
  AddInfo('Not locked: '+IntToStr(Stats.OplossingenUitelkaar));
  AddInfo('Checking '+IntToStr(Stats.TotalPieceChecked)+' pieces');
  AddInfo('Backtracking '+IntToStr(Stats.TotalPieceBackTrack)+' times');
  AddInfo('Placing '+IntToStr(Stats.TotalPieceFit)+' pieces');
  AddInfo('Moving '+IntToStr(Stats.TotalPieceMoved)+' pieces');
  AddInfo('Checking '+IntToStr(Stats.TotalPuzzleMoveCheck)+' assemblies for movements');
{$IFDEF TIMERS}
  QueryPerformanceCounter(  lpPerformanceCount2);
  QueryPerformanceFrequency(lpPerformanceFreq);
  AssemblyTime    := AssemblyTime   +(lpPerformanceCount2-lpPerformanceCount1)-6;
  AddInfo('***************Timers');
  AddInfo('AssemblyTime       '+FloatToStrF(AssemblyTime     /lpPerformanceFreq,ffNumber,18,7));
  AddInfo('DisassemblyTime    '+FloatToStrF(DisassemblyTime  /lpPerformanceFreq,ffNumber,18,7));
  AddInfo('DistanceCheckTime  '+FloatToStrF(DistanceCheckTime/lpPerformanceFreq,ffNumber,18,7));
  AddInfo('MoveCheckTime      '+FloatToStrF(MoveCheckTime    /lpPerformanceFreq,ffNumber,18,7));
{$ENDIF}
end;


(******************************************************************************************************)
(*********************************                   **************************************************)
(********************************* NEW DISASSEMBLING **************************************************)
(*********************************                   **************************************************)
(******************************************************************************************************)

procedure TPuzzleSolver.CreateDistanceArray(var OplPos : TOplossingPos; CurrentPos : AlleStukjesPositiesType);
{
  Vult DistanceArray.... een variabel met de relatieve afstand tussen alle stukjes over alle assen
}
var
  CheckPiece : array[1..MaxStukjes] of boolean;
(*
  procedure EmptyDistanceArray;
  begin
    fillchar(DistanceArray,SizeOf(DistanceArray),$FF);
  end;
*)
  procedure CheckDistances(PieceNr1 : byte);
  var
    PieceNr2   : integer;
    I3D1       : TInt3D;
    I3D2       : TInt3D;
    I3D3       : TInt3D;
    I3D4       : TInt3D;
    I3DMinFrom : TInt3D;
    I3DMinTo   : TInt3D;
    I3DMaxFrom : TInt3D;
    I3DMaxTo   : TInt3D;
    XOverlap   : boolean;
    YOverlap   : boolean;
    ZOverlap   : boolean;

{    P1SmallestSet : boolean;
    P2SmallestSet : boolean;}
    SmallestVal : integer;
    SmallestValReached : integer;

    D1 : ^TDistanceVar;
    D2 : ^TDistanceVar;

//    I3DScan : TInt3D;
    X,Y,Z,
    Z1,Z2   : integer;

    function CheckOverlapGetMinAndMaxRange(    I1,I2,
                                               I3,I4         : TInt3DField;
                                           var MinFrom,MinTo,
                                               MaxFrom,MaxTo : TInt3DField) : boolean;
    begin
      Result := not((I2<I3) or (I4<I1));
      if Result then
      begin
        if I3>I1 then
        begin
          MinFrom := I3;
          MaxFrom := I1;
        end
        else
        begin
          MinFrom := I1;
          MaxFrom := I3;
        end;

        if I2<I4 then
        begin
          MinTo := I2;
          MaxTo := I4;
        end
        else
        begin
          MinTo := I4;
          MaxTo := I2;
        end;
      end
      else
      begin
        if I2>I3 then
        begin
          MaxFrom := I3;
          MinFrom := I4;
          MinTo   := I1;
          MaxTo   := I2;
        end
        else
        begin
          MaxFrom := I1;
          MinFrom := I2;
          MinTo   := I3;
          MaxTo   := I4;
        end;
      end;
    end;

    function GetMinAndMaxForPiece(PieceNr : integer; var I3D1,I3D2 : TInt3D) : boolean;
    begin
      I3D1 := CurrentPos[PieceNr];
      Result := (abs(I3D1.X)<100) and
                (abs(I3D1.Y)<100) and
                (abs(I3D1.Z)<100);

      if Result then
      begin
        inc3D(I3D1,GetXYZFromDataPos(PuzzleData.ResultObj.Max,OplPos[PieceNr].Offset));
        I3D2 := I3D1;
        with RotationCache[PieceNr] do
          inc3D(I3D2,Max);
        dec(I3D2.X);
        dec(I3D2.Y);
        dec(I3D2.Z);
      end;
    end;

    function CheckForBlock(PNr : integer; I3D : TInt3D) : boolean;
    begin
      Result := false;
      if (X<I3D.X) then exit;
      if (Y<I3D.Y) then exit;
      if (Z<I3D.Z) then exit;
      I3D.X := X-I3D.X;
      I3D.Y := Y-I3D.Y;
      I3D.Z := Z-I3D.Z;
      with RotationCache[PNr] do
      begin
        if (I3D.X>=Max.X) then exit;
        if (I3D.Y>=Max.Y) then exit;
        if (I3D.Z>=Max.Z) then exit;
        Result := RotObj.Data[(Max.X*(Max.Y*I3D.Z
                                           +I3D.Y))
                                           +I3D.X  ] <> 0;
      end;
    end;

    procedure SetIfSmaller(var A : TDistanceVar; B : integer);
    begin
      if (B<A) then
      begin
        if B=SmallestVal then
          inc(SmallestValReached);
        A := B;
      end;
    end;

    procedure CheckBlockDistance(DistVar : integer);
    begin
      if CheckForBlock(PieceNr1,I3D1) then
      begin
        Z1 := DistVar;
        if (Z2<>32000) then
          SetIfSmaller(D2^, Z1-Z2-1);
      end
      else
        if CheckForBlock(PieceNr2,I3D3) then
        begin
          Z2 := DistVar;
          if Z1<>32000 then
            SetIfSmaller(D1^, Z2-Z1-1);
        end
    end;

  begin
    if GetMinAndMaxForPiece(PieceNr1,I3D1,I3D2) then
      for PieceNr2 := PieceNr1+1 to ThePuzzle.PieceCount do
        if CheckPiece[PieceNr1] or CheckPiece[PieceNr2] then
        if GetMinAndMaxForPiece(PieceNr2,I3D3,I3D4) then
        begin
          XOverlap := CheckOverlapGetMinAndMaxRange(I3D1.X,I3D2.X,I3D3.X,I3D4.X,I3DMinFrom.X,I3DMinTo.X,I3DMaxFrom.X,I3DMaxTo.X);
          YOverlap := CheckOverlapGetMinAndMaxRange(I3D1.Y,I3D2.Y,I3D3.Y,I3D4.Y,I3DMinFrom.Y,I3DMinTo.Y,I3DMaxFrom.Y,I3DMaxTo.Y);
          ZOverlap := CheckOverlapGetMinAndMaxRange(I3D1.Z,I3D2.Z,I3D3.Z,I3D4.Z,I3DMinFrom.Z,I3DMinTo.Z,I3DMaxFrom.Z,I3DMaxTo.Z);

          D1 := @DistanceArray[PieceNr1,PieceNr2,3];
          D2 := @DistanceArray[PieceNr2,PieceNr1,3];
          D1^ := 127;
          D2^ := 127;
(*
          SmallestValReached := 0;
          if XOverlap and YOverLap then
          begin
            if not ZOverlap then
              if I3D1.Z<I3D3.Z then
              begin
                P1 := Piece1;
                P2 := Piece2;
              end
              else
              begin
                P1 := Piece2;
                P2 := Piece1;
              end;

            for X := I3DMinFrom.X to I3DMinTo.X do
            begin
              for Y := I3DMinFrom.Y to I3DMinTo.Y do
              begin
                Z1 := 32000;
                Z2 := 32000;
                if ZOverlap then
                begin
                  SmallestVal := 0;
                  for Z := I3DMaxFrom.Z to I3DMaxTo.Z do
                    CheckBlockDistance(Z);
                  if SmallestValReached>=2 then
                    break;
                end
                else
                begin
                  for Z := I3DMinFrom.Z downto I3DMaxFrom.Z do
                    if CheckForBlock2(PNr1,I3DMaxFrom) then
                    begin
                      Z1 := DistVar;
                      break;
                    end;
                  if (Z1<>32000) then
                  begin
                    for Z := I3DMinTo.Z to I3DMaxTo.Z do
                      if CheckForBlock2(PNr2,I3DMinTo) then
                      begin
                        Z2 := DistVar;
                        break;
                      end;
                    if (Z2<>32000) then
                    begin
                      if (Z2=I3DMinTo.Z) and (Z1=I3DMinFrom.Z) then
                      begin
                        SmallestValReached := 2;
                        break;
                      end;
                    end;
                  end;
                end;
              end;
              if SmallestValReached>=2 then
                break;
            end;

*)
          SmallestValReached := 0;
          if XOverlap and YOverLap then
            for X := I3DMinFrom.X to I3DMinTo.X do
            begin
              for Y := I3DMinFrom.Y to I3DMinTo.Y do
              begin
                Z1 := 32000;
                Z2 := 32000;
                if ZOverlap then
                begin
                  SmallestVal := 0;
                  for Z := I3DMaxFrom.Z to I3DMaxTo.Z do
                    CheckBlockDistance(Z);
                  if SmallestValReached>=2 then
                    break;
                end
                else
                begin
                  SmallestVal := I3DMinTo.Z-I3DMinFrom.Z-1;
                  for Z := I3DMaxFrom.Z to I3DMinFrom.Z do
                    CheckBlockDistance(Z);
                  for Z := I3DMinTo.Z to I3DMaxTo.Z do
                    CheckBlockDistance(Z);
                  if SmallestValReached>=1 then
                  begin
                    inc(SmallestValReached);
                    break;
                  end;
                end;
              end;
              if SmallestValReached>=2 then
                break;
            end;

          dec(integer(D1),SizeOf(TDistanceVar));
//          D1 := @DistanceArray[PieceNr1,PieceNr2,2];
          dec(integer(D2),SizeOf(TDistanceVar));
//          D2 := @DistanceArray[PieceNr2,PieceNr1,2];
          D1^ := 127;
          D2^ := 127;

          SmallestValReached := 0;
          if XOverlap and ZOverLap then
            for X := I3DMinFrom.X to I3DMinTo.X do
            begin
              for Z := I3DMinFrom.Z to I3DMinTo.Z do
              begin
                Z1 := 32000;
                Z2 := 32000;
                if YOverlap then
                begin
                  SmallestVal := 0;
                  for Y := I3DMaxFrom.Y to I3DMaxTo.Y do
                    CheckBlockDistance(Y);
                  if SmallestValReached>=2 then
                    break;
                end
                else
                begin
                  SmallestVal := I3DMinTo.Z-I3DMinFrom.Z-1;
                  for Y := I3DMaxFrom.Y to I3DMinFrom.Y do
                    CheckBlockDistance(Y);
                  for Y := I3DMinTo.Y   to I3DMaxTo.Y   do
                    CheckBlockDistance(Y);
                  if SmallestValReached>=1 then
                  begin
                    inc(SmallestValReached);
                    break;
                  end;
                end;
              end;
              if SmallestValReached>=2 then
                break;
            end;

          dec(integer(D1),SizeOf(TDistanceVar));
//          D1 := @DistanceArray[PieceNr1,PieceNr2,1];
          dec(integer(D2),SizeOf(TDistanceVar));
//          D2 := @DistanceArray[PieceNr2,PieceNr1,1];
          D1^ := 127;
          D2^ := 127;

          SmallestValReached := 0;
          if YOverlap and ZOverLap then
            for Z := I3DMinFrom.Z to I3DMinTo.Z do
            begin
              for Y := I3DMinFrom.Y to I3DMinTo.Y do
              begin
                Z1 := 32000;
                Z2 := 32000;
                if XOverlap then
                begin
                  SmallestVal := 0;
                  for X := I3DMaxFrom.X to I3DMaxTo.X do
                    CheckBlockDistance(X);
                  if SmallestValReached>=2 then
                    break;
                end
                else
                begin
                  SmallestVal := I3DMinTo.Z-I3DMinFrom.Z-1;
                  for X := I3DMaxFrom.X to I3DMinFrom.X do
                    CheckBlockDistance(X);
                  for X := I3DMinTo.X   to I3DMaxTo.X   do
                    CheckBlockDistance(X);
                  if SmallestValReached>=1 then
                  begin
                    inc(SmallestValReached);
                    break;
                  end;
                end;
              end;
              if SmallestValReached>=2 then
                break;
            end;

        end;
  end;

var
  Tel : integer;
{$IFDEF TIMERS}
  lpPerformanceCount1 : TLargeInteger;
  lpPerformanceCount2 : TLargeInteger;
  lpPerformanceFreq   : TLargeInteger;
{$ENDIF}
begin
  inc(Stats.TotalPuzzleMoveCheck);
{$IFDEF TIMERS}
  QueryPerformanceCounter(lpPerformanceCount1);
{$ENDIF}
  for tel := 1 to PuzzleData.PieceCount do
  begin
    CheckPiece[Tel] := (OplPos[Tel].Rotation<>RotationCacheInfo[Tel].Rotation) or
                       (OplPos[Tel].Offset  <>RotationCacheInfo[Tel].Offset  ) or
                       (CurrentPos[tel].X   <>RotationCacheInfo[Tel].Pos.X   ) or
                       (CurrentPos[tel].Y   <>RotationCacheInfo[Tel].Pos.Y   ) or
                       (CurrentPos[tel].Z   <>RotationCacheInfo[Tel].Pos.Z   );

    RotationCacheInfo[Tel].Rotation := OplPos[Tel].Rotation;
    RotationCacheInfo[Tel].Offset   := OplPos[Tel].Offset;
    RotationCacheInfo[Tel].Pos.X    := CurrentPos[tel].X;
    RotationCacheInfo[Tel].Pos.Y    := CurrentPos[tel].Y;
    RotationCacheInfo[Tel].Pos.Z    := CurrentPos[tel].Z;

    RotationCache[tel] := StukInfo[Tel].Rotations[OplPos[Tel].Rotation];
  end;

  for tel := 1 to PuzzleData.PieceCount-1 do
    CheckDistances(Tel);

{$IFDEF TIMERS}
  QueryPerformanceCounter(lpPerformanceCount2);
  DistanceCheckTime := DistanceCheckTime+(lpPerformanceCount2-lpPerformanceCount1)-6;
//  DisassemblyTime   := DisassemblyTime  -(lpPerformanceCount2-lpPerformanceCount1)-1;
{$ENDIF}
end;

var
  CurrentPos     : AlleStukjesPositiesType;
  OutOffPuzzle   : array[1..MaxStukjes] of boolean;
  SubMoveLevel   : array[1..MaxStukjes] of byte;
  PiecesStillInPuzzleCount : integer;
//  PieceRemoveLevel    : integer;

    PrevMovesCount : integer;

    MoveExitNr     : integer;
    MoveExitPieceNr: integer;

    CurMoves       : PMoveCache;
    NewMoves       : PMoveCache;

    Piece1Index    : integer;
    TreeDepth      : integer;

    MaxPiecesToMove: integer;

    Angle      : integer;
    MovePiece  : TPieceBooleans;
    NewPos     : AlleStukjesPositiesType;

function TPuzzleSolver.CreateDisassembly(var pOplPos : TOplossingPos) : boolean;

  function GetAPieceOutOfThePuzzle(var pOplPos : TOplossingPos; var CurrentPos : AlleStukjesPositiesType) : boolean;

    procedure GetNewMovesInCurMoves;
    var
      Temp : pointer;
    begin
      Temp := CurMoves;
      CurMoves := NewMoves;
      NewMoves := Temp;
      NewMoves^.Count := 0;
    end;

    function AddNewPos(pFromNr : integer) : boolean;
    var
      Tel    : integer;
      NewRec : TPrevMoveRecord;
      I3D    : TInt3D;
    begin
      if TrackDisassembling then
      begin
        CurOplCount := 0;
        CurOplPos[1] := NewPos;
        UpdateTracker;
      end;

      {Maak new record aan}
      fillchar(NewRec,SizeOf(NewRec),0);
      I3D := NewPos[Piece1Index];
      for Tel := Piece1Index+1 to ThePuzzle.PuzzleSolver.PuzzleData.PieceCount do
        if not OutOffPuzzle[Tel] then {Als ze uit de puzzel zijn doen ze niet meer mee met de vergelijking voor verplaatsing}
        begin
          NewRec.Positions[Tel] := NewPos[Tel];
          Dec3D(NewRec.Positions[Tel],I3D);
        end;

      {Komt deze al voor in de lijst van moves?}
      for tel := 1 to PrevMovesCount do
        if CompareMem(@PrevMoves[tel].Positions,@NewRec.positions,SizeOf(NewRec.positions)) then
        begin
          Result := false;
          exit;
        end;

      if PrevMovesCount>=MaxMovesPerPiece then
      begin
        AddInfo('Prev-moves overflow at level '+IntToStr(TreeDepth));
        Result := false;
        exit;
      end;

      {Hij komt niet voor in de bestaande moves dus verder invullen en onthouden}
      NewRec.FromNr := pFromNr;
      NewRec.Piece1Ofs := NewPos[Piece1Index];
      inc(PrevMovesCount);
      PrevMoves[PrevMovesCount] := NewRec;

      {Nieuwe move onthouden met pointer naar de net toegevoegde}
      with NewMoves^ do
      begin
        if Count>=MaxMovesPerPiece then
        begin
          AddInfo('New-moves overflow at level '+IntToStr(TreeDepth));
          Result := false;
          exit;
        end;
        inc(Count);
        Moves[Count].FromNr     := PrevMovesCount;
        Moves[Count].Positions  := NewPos;
        Moves[Count].FromPieces := MovePiece;
        Moves[Count].Angle      := Angle
      end;

      Result := true;
    end;

    procedure ExpandMove(var NewMove : TNewMoveRecord);
    var
      PieceNr    : integer;
      MaxMoveLen : integer;
      MoveCount  : integer;

      procedure DoMovePiece(PieceNr : integer);
      var
        PieceNr2 : integer;
        HitCount : integer;
      begin
        inc(MoveCount);
        if MoveCount>MaxPiecesToMove then
          exit;
        MovePiece[PieceNr] := true;

        for PieceNr2 := 1 to PuzzleData.PieceCount do
          if not MovePiece[PieceNr2] then
            if not OutOffPuzzle[PieceNr2] then
            begin
              if Angle>0 then
                HitCount := DistanceArray[PieceNr2,PieceNr,Angle]
              else
                HitCount := DistanceArray[PieceNr,PieceNr2,Angle*-1];

              if HitCount=0 then
              begin
                DoMovePiece(PieceNr2);
                if MoveCount>MaxPiecesToMove then
                  exit;
              end
              else
                if HitCount>0 then
                  if HitCount<MaxMoveLen then
                    MaxMoveLen := HitCount;
            end;
      end;

      procedure DoAddMove(MoveCount : integer);
      var
        Tel         : integer;
      begin
        NewPos := NewMove.Positions;
        if MoveCount=OutOfPuzPos then
        case Angle of
           3: for Tel := 1 to ThePuzzle.PieceCount do if MovePiece[Tel] then NewPos[Tel].Z := -OutOfPuzPos;
           2: for Tel := 1 to ThePuzzle.PieceCount do if MovePiece[Tel] then NewPos[Tel].Y := -OutOfPuzPos;
           1: for Tel := 1 to ThePuzzle.PieceCount do if MovePiece[Tel] then NewPos[Tel].X := -OutOfPuzPos;
          -1: for Tel := 1 to ThePuzzle.PieceCount do if MovePiece[Tel] then NewPos[Tel].X :=  OutOfPuzPos;
          -2: for Tel := 1 to ThePuzzle.PieceCount do if MovePiece[Tel] then NewPos[Tel].Y :=  OutOfPuzPos;
          -3: for Tel := 1 to ThePuzzle.PieceCount do if MovePiece[Tel] then NewPos[Tel].Z :=  OutOfPuzPos;
        end
        else
        case Angle of
           3: for Tel := 1 to ThePuzzle.PieceCount do if MovePiece[Tel] then dec(NewPos[Tel].Z,MoveCount);
           2: for Tel := 1 to ThePuzzle.PieceCount do if MovePiece[Tel] then dec(NewPos[Tel].Y,MoveCount);
           1: for Tel := 1 to ThePuzzle.PieceCount do if MovePiece[Tel] then dec(NewPos[Tel].X,MoveCount);
          -1: for Tel := 1 to ThePuzzle.PieceCount do if MovePiece[Tel] then inc(NewPos[Tel].X,MoveCount);
          -2: for Tel := 1 to ThePuzzle.PieceCount do if MovePiece[Tel] then inc(NewPos[Tel].Y,MoveCount);
          -3: for Tel := 1 to ThePuzzle.PieceCount do if MovePiece[Tel] then inc(NewPos[Tel].Z,MoveCount);
        end;

        inc(Stats.TotalPieceMoved);
        AddNewPos(NewMove.FromNr);
//        AddInfo('AddMove '+IntToStr(NewMove.FromNr)+'->'+IntToStr(PrevMovesCount));
      end;

    var
      MoveCounter : integer;
      AngleTel    : integer;
{$IFDEF TIMERS}
      lpPerformanceCount1 : TLargeInteger;
      lpPerformanceCount2 : TLargeInteger;
{$ENDIF}
    begin
//      AddInfo('ScanMove '+IntToStr(NewMove.FromNr));
      CreateDistanceArray(pOplPos,NewMove.Positions);

      {Check current tree depth}
      for AngleTel := -3 to 3 do
        if AngleTel<>0 then
          for PieceNr := 1 to ThePuzzle.PieceCount do
            if not OutOffPuzzle[PieceNr] and (SubMoveLevel[PieceNr]=0) then
            if NewMove.FromPieces[PieceNr] and ((NewMove.Angle=(AngleTel*-1)) or (NewMove.Angle=AngleTel)) then
            begin
//              AddInfo('Move ignored');
            end
            else
            begin
              Angle := AngleTel;
              {Determine what to move}
              fillchar(MovePiece,SizeOf(MovePiece),false);

              {Determine the max length of this move}
              MaxMoveLen := OutOfPuzPos;
              MoveCount := 0;
{$IFDEF TIMERS}
              QueryPerformanceCounter(lpPerformanceCount1);
{$ENDIF}
              DoMovePiece(PieceNr);
{$IFDEF TIMERS}
              QueryPerformanceCounter(lpPerformanceCount2);
              MoveCheckTime   := MoveCheckTime  +(lpPerformanceCount2-lpPerformanceCount1)-12;
{$ENDIF}
              if MoveCount<=MaxPiecesToMove then
              begin
                if MaxMoveLen=OutOfPuzPos then
                begin
                  if (MoveCount>1) then
                  begin
                    case abs(Angle) of
                       1: MaxMoveLen := ThePuzzle.ResultObj.Max.X*2;
                       2: MaxMoveLen := ThePuzzle.ResultObj.Max.Y*2;
                       3: MaxMoveLen := ThePuzzle.ResultObj.Max.Z*2;
                    end;
                    DoAddMove(MaxMoveLen);
                    MoveExitNr := PrevMovesCount;
                    MoveExitPieceNr := 0;
                    CurrentPos := NewPos;

//                    AddInfo('Created sub solution and pushed the following pieces on the stack:');
                    for MoveCounter := 1 to ThePuzzle.PieceCount do
                      if not MovePiece[MoveCounter] and not OutOffPuzzle[MoveCounter] then
                      begin
                        if SubMoveLevel[MoveCounter]=0 then
                          dec(PiecesStillInPuzzleCount);
                        inc(SubMoveLevel[MoveCounter]);
//                        AddInfo('Piece pushed '+IntToStr(MoveCounter)+','+IntToStr(SubMoveLevel[MoveCounter]));
                      end;

                    exit;
                  end
                  else
                  begin
                    DoAddMove(MaxMoveLen);
                    MoveExitPieceNr := PieceNr;
                    MoveExitNr := PrevMovesCount;
                    CurrentPos := NewPos;
                    dec(PiecesStillInPuzzleCount,MoveCount);
//                    AddInfo('Removed '+IntToStr(ThePuzzle.PuzzleSolver.PuzzleData.PieceCount-PiecesStillInPuzzleCount)+' piece(s) in '+IntToStr(TreeDepth)+' levels after checking '+IntToStr(PrevMovesCount)+' moves');
                    exit;
                  end;
                end
                else
                  for MoveCounter := 1 to MaxMoveLen do
                    DoAddMove(MoveCounter);

              end;
            end;
    end;

    procedure PopSubMoves;
    var
      MoveCounter : integer;
    begin
      if PiecesStillInPuzzleCount=0 then
      begin
        for MoveCounter := 1 to ThePuzzle.PieceCount do
          if SubMoveLevel[MoveCounter]<>0 then
          begin
//            AddInfo('Piece poped '+IntToStr(MoveCounter)+','+IntToStr(SubMoveLevel[MoveCounter]));
            dec(SubMoveLevel[MoveCounter]);
            if SubMoveLevel[MoveCounter]=0 then
              inc(PiecesStillInPuzzleCount);
          end;
      end;
    end;

    procedure SetInOplossingInfo;
    var
      MoveNr : integer;
      Tel    : integer;
    begin
      for MoveNr := OplPos.OplCount+TreeDepth downto OplPos.OplCount+1 do
        with PrevMoves[MoveExitNr] do
        begin
          if MoveNr>1 then
            OplPos.OplPos[MoveNr] := OplPos.OplPos[OplPos.OplCount];
          OplPos.OplPos[MoveNr  ][Piece1Index] := Piece1Ofs;
          for Tel := Piece1Index+1 to ThePuzzle.PuzzleSolver.PuzzleData.PieceCount do
          if not OutOffPuzzle[Tel] then
          begin
            OplPos.OplPos[MoveNr][Tel].X := Positions[Tel].X+Piece1Ofs.X;
            OplPos.OplPos[MoveNr][Tel].Y := Positions[Tel].Y+Piece1Ofs.Y;
            OplPos.OplPos[MoveNr][Tel].Z := Positions[Tel].Z+Piece1Ofs.Z;
          end;
          fillchar(OplPos.OplShift[MoveNr],sizeof(OplPos.OplShift[MoveNr]),0);
          MoveExitNr := FromNr;
        end;
      OplPos.OplCount := OplPos.OplCount+TreeDepth;
      if MoveExitPieceNr<>0 then
        OutOffPuzzle[MoveExitPieceNr] := true;
    end;

  var
    Tel       : integer;
  begin
    for Tel := 1 to ThePuzzle.PuzzleSolver.PuzzleData.PieceCount do
      if not OutOffPuzzle[Tel] then
      begin
        Piece1Index := Tel;
        break;
      end;

    MaxPiecesToMove := ((PiecesStillInPuzzleCount) div 2);
    if MaxPiecesToMove<=0 then
      MaxPiecesToMove := 1;
    MoveExitNr       := 0;
    PrevMovesCount   := 0;
    MoveCache1.Count := 0;
    MoveCache2.Count := 0;
    CurMoves := @MoveCache1;
    NewMoves := @MoveCache2;

    Angle := 0;
    fillchar(MovePiece,SizeOf(MovePiece),0);
    NewPos := CurrentPos;
    AddNewPos(0);
    TreeDepth := 0;
    repeat
      inc(TreeDepth);
      GetNewMovesInCurMoves;
      for Tel := 1 to CurMoves^.Count do
      begin
        ExpandMove(CurMoves^.Moves[Tel]);
        if MoveExitNr<>0 then
        begin
          SetInOplossingInfo;
          PopSubMoves;
          Result := true;
          exit;
        end;
      end;
    until NewMoves^.Count=0;
//    AddInfo('Reached dead end in '+IntToStr(TreeDepth)+' levels after checking '+IntToStr(PrevMovesCount)+' moves');
    Result := false;
  end;

  procedure CreateShiftsFromMoves;
  var
    Tel     : integer;
    PieceNr : integer;
//!!2003    DiffSet : boolean;
  begin
    fillchar(OplPos.OplShift[1],SizeOf(OplPos.OplShift[1]),0);
    for Tel := 2 to OplPos.OplCount do
    with OplPos.OplShift[Tel] do
    begin
      Count := 0;
      for PieceNr := 1 to ThePuzzle.PuzzleSolver.PuzzleData.PieceCount do
      begin
//!!2003        DiffSet := false; //!!2003 deze moet buiten de loop anders heeft ie geen zin temp. verwijderd
        if not CompareMem(@OplPos.OplPos[Tel,PieceNr],@OplPos.OplPos[Tel-1,PieceNr],SizeOf(TInt3D)) then
        begin
//!!2003          if not DiffSet then
          begin
            Verpl :=    OplPos.OplPos[Tel  ,PieceNr];
            Dec3D(Verpl,OplPos.OplPos[Tel-1,PieceNr]);
//!!2003            DiffSet := true;
          end;
          inc(Count);
          Pieces[Count] := PieceNr;
        end;
      end;
    end;
    dec(OplPos.OplCount);{!!!!!!!!! is dit wel goed??????????}
  end;

{$IFDEF TIMERS}
var
  lpPerformanceCount1 : TLargeInteger;
  lpPerformanceCount2 : TLargeInteger;
  lpPerformanceFreq   : TLargeInteger;
{$ENDIF}
begin
{$IFDEF TIMERS}
  QueryPerformanceCounter(lpPerformanceCount1);
{$ENDIF}
  PiecesStillInPuzzleCount := ThePuzzle.PieceCount;
  Result := true;
  OplPos.OplCount := 1;
  fillchar(OutOffPuzzle,SizeOf(OutOffPuzzle),0);
  fillchar(OplPos.OplPos^[1],SizeOf(OplPos.OplPos^[1]),0);
  fillchar(OplPos.OplShift^[1],SizeOf(OplPos.OplShift^[1]),0);
  fillchar(CurrentPos,SizeOf(CurrentPos),0);
  fillchar(SubMoveLevel,SizeOf(SubMoveLevel),0);

  {Net zolang tot alle stukjes uit de puzzel zijn}
  while PiecesStillInPuzzleCount>0 do
    if not GetAPieceOutOfThePuzzle(pOplPos,CurrentPos) then
    begin
      Result := false;
      break;
    end;

  CreateShiftsFromMoves;

{$IFDEF TIMERS}
  QueryPerformanceCounter(lpPerformanceCount2);
  DisassemblyTime := DisassemblyTime+(lpPerformanceCount2-lpPerformanceCount1)-6;
//  AssemblyTime    := AssemblyTime   -(lpPerformanceCount2-lpPerformanceCount1)-12;
{$ENDIF}
end;

(******************************************************************************************************)
(*********************************                   **************************************************)
(********************************* SOLVER ALGEMEEN   **************************************************)
(*********************************                   **************************************************)
(******************************************************************************************************)

procedure TPuzzleSolver.UpdateStats;
var
  Max  : real;
  Prog : real;
  Tel  : integer;
begin
  if PiecesAnalyzed and ThePuzzle.BusySolving then
  begin
    Max     := 1;
    Prog    := 0;
    for tel := 1 to RecurseCount do
    begin
      Max := Max*Stats.RecurseCountTo[tel];
      if Max=0 then
      begin
        Stats.Progress := 0;
        break;
      end;
      if Stats.RecurseProgress[tel]<>0 then
        Prog := Prog+((Stats.RecurseProgress[tel]-1) / Max);
    end;
    Stats.Progress := trunc(Prog*100000);

    if StartTimeSet then
    try
      Stats.MSecsEllapsed := Stats.MSecsEllapsed+trunc(TimeStampToMSecs(DateTimeToTimeStamp(Now))-TimeStampToMSecs(DateTimeToTimeStamp(StartTime)));
      StartTime := Now;
      if (Stats.MSecsEllapsed>0) and (Prog<1) then
        Stats.MSecsLeft  := trunc((1-Prog)*(1/Prog)*(Stats.MSecsEllapsed));
    except
    end;
  end;
  ThePuzzle.PuzzleStats := Stats;
end;

constructor TPuzzleSolver.Create;
begin
  fillchar(RotationCacheInfo,SizeOf(RotationCacheInfo),$FF);
  RecurseCount := 0;
  AbortSolver := false;
  fillchar(StukInfo,Sizeof(StukInfo),0);
  fillchar(OplossingObj,SizeOf(OplossingObj),0);
  OplBlokCount := 0;
  Fillchar(OplOffsets,sizeof(OplOffsets),0);
  EmptyRoomInPuzzle := 0;
  fillchar(OplRandOffsets,SizeOf(OplRandOffsets),0);
  OplRandBlokCount := 0;
  fillchar(OplossingPos,SizeOf(OplossingPos),0);

  GetMem(OplPos.OplPos,  MaxOplStappenTotaal*SizeOf(AlleStukjesPositiesType));
  GetMem(OplPos.OplShift,MaxOplStappenTotaal*SizeOf(SchuifEntType)          );
  fillchar(OplPos.OplPos^,MaxOplStappenTotaal*SizeOf(AlleStukjesPositiesType),0);

  inherited Create(false);
end;

destructor TPuzzleSolver.Destroy;
var
  Tel : integer;
begin
  CleanUpPiecePlacementInfo;
  Terminate;
  for tel := 1 to 300 do
  begin
    Sleep(10);
    if SolverClosed then
      break;
  end;
  inherited;
  FreeMem(OplPos.OplPos,  MaxOplStappenTotaal*SizeOf(AlleStukjesPositiesType));
  FreeMem(OplPos.OplShift,MaxOplStappenTotaal*SizeOf(SchuifEntType)          );
end;

procedure TPuzzleSolver.UpdateTracker;
begin
  if assigned(OnUpdateTracker) then
    OnUpdateTracker;
end;

procedure TPuzzleSolver.AddInfo(const S : string);
begin
  ThePuzzle.PuzzleLog.Add(FormatDateTime('hh:mm:ss.zz ',Now)+S);
end;

procedure TPuzzleSolver.ShowInfo(const S : string);
begin
  ShowInfoStr := S;
(*
  if Assigned(OnShowInfo) then
  begin
    ShowInfoStr := S;
    Synchronize(OnShowInfo);
  end;
*)
end;

procedure TPuzzleSolver.DoFinished;
begin
  if Assigned(OnFinish) then
    Synchronize(OnFinish);
end;

procedure TPuzzleSolver.DoStart;
begin
  if Assigned(OnStart) then
    Synchronize(OnStart);
end;

procedure TPuzzleSolver.DoAnalyzeResult;
begin
  if Assigned(OnAnalyzeResult) then
    Synchronize(OnAnalyzeResult);
end;

procedure TPuzzleSolver.StartSolve(AnalyzeOnly : boolean);
begin
  PuzzleData.BusySolving := true;
  DoSolve   := not AnalyzeOnly;
  DoAnalyze := true;
end;

procedure TPuzzleSolver.SetPriority(B : byte);
begin
  case B of
    0: SetThreadPriority(Handle,THREAD_PRIORITY_IDLE );
    1: SetThreadPriority(Handle,THREAD_PRIORITY_LOWEST );
    2: SetThreadPriority(Handle,THREAD_PRIORITY_BELOW_NORMAL );
    3: SetThreadPriority(Handle,THREAD_PRIORITY_NORMAL );
    4: SetThreadPriority(Handle,THREAD_PRIORITY_ABOVE_NORMAL );
    5: SetThreadPriority(Handle,THREAD_PRIORITY_HIGHEST );
    6: SetThreadPriority(Handle,THREAD_PRIORITY_HIGHEST+1 );
{    6: SetThreadPriority(Handle,THREAD_PRIORITY_TIME_CRITICAL );}
  end;
end;

procedure TPuzzleSolver.Execute;
begin
  try
  repeat
    try
    if DoAnalyze then
    begin
      AddInfo('******************************Analyzing************************');
      AbortSolver := false;
      DoStart;
      if PiecesAnalyzed or ScanPuzzelStukjes then
      begin
        DoAnalyzeResult;
        if DoSolve then
        begin
          StartTime := Now;
          StartTimeSet := true;
          ThePuzzle.SolveStart := true;
          SolveAction := saAssembling;
          AddInfo('******************************Start solving************************');
          ZetEmMaarInElkaar;
          ShowInfo('Sorting solutions');
          ThePuzzle.SolveSolutions.Sort;

          if AbortSolver then
          begin
            SolveAction := saAborted;
            AddInfo('******************************Solving aborted************************');
            ShowInfo('Aborted');
          end
          else
          begin
            ThePuzzle.SolveFinished := true;
            SolveAction := saFinished;
            AddInfo('******************************Finished solving************************');
            ShowInfo('Finished');
          end;
        end
        else
          AddInfo('*******************************************************************');
      end
      else
      begin
        ShowInfo('Error');
        CleanUpPiecePlacementInfo;
        SolveAction := saError;
        AddInfo('*************************Error during analyze************************');
      end;
      PuzzleData.BusySolving := false;
      DoFinished;
      DoAnalyze := false;
      DoSolve := false;
    end
    else
      Sleep(100);
    except
      writeln('asdfads');
    end;
  until Terminated;
  SolverClosed := true;
  except
  end;
end;


end.

