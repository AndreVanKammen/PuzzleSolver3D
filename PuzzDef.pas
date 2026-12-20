unit PuzzDef;

interface

uses
  Windows,
  Registry,
  SysUtils,
  AKTypes,
  Graphics;

const
  OutOfPuzPos         =   41; 
  SolveEngineVersion  =    3;

  MaxMovesPerPiece    = 10000; {Maximum aantal moves om een stuk eruit te halen}

  MaxOplStappen       =  100; {Maximum aantal schuivingen naar oplossing van stukje eruit}
  MaxOplStappenTotaal =  250; {Maximum aantal schuivingen naar oplossing van puzzel}
  MaxMogOffsets       = 2000; {Maximum aantal posities van 1 stukje in de puzzel}

{  MaxOplossingen      = 100;}
  MaxStukjes = 32; {Maximum aantal stukjes in de puzzel}
  PuzzelMaxX = 24;
  PuzzelMaxY = PuzzelMaxX;
  PuzzelMaxZ = PuzzelMaxX;
  PuzzelMaxDataSize = PuzzelMaxX*PuzzelMaxY*PuzzelMaxZ;
  OriginalDemoString = 'This is a demonstration version. If you like this program please register so you can save the puzzles and their solutions.... ';
  LicenceName : string = '';
  LicenceKey  : string = '';
  VersionNumber : string = '0.97';

type
  TRotationNr       = 0..23;
  TPiecePlacementNr = 1..MaxMogOffsets;
  TPieceNr          = 1..MaxStukjes;
  TPuzzleOffset     = word {0..PuzzelMaxDataSize};

  TModified = (tmNotModified,tmEdit,tmSolve);

  TPuzzleStats = record
    OplossingenUitelkaar  : longint;
    OplossingenInElkaar   : longint;
    TotalPieceChecked     : Int64;
    TotalPieceBackTrack   : Int64;
    TotalPieceFit         : Int64;
    Progress              : integer;
    RecurseProgress       : array[1..MaxStukjes] of integer;
    RecurseCountTo        : array[1..MaxStukjes] of integer;
    MSecsLeft             : Int64;
    MSecsEllapsed         : Int64;
    TotalPieceMoved       : Int64;
    TotalPuzzleMoveCheck  : Int64;
  end;

  PPiecePlacement  = ^TPiecePlacement;
  TPiecePlacement = record
    Offset   : TPuzzleOffset;
    Rotation : byte;
  end;
  TPiecePlacements = array[TPiecePlacementNr] of TPiecePlacement;

  PPlacementInfo = ^TPlacementInfo;
  TPlacementInfo = record
    PlacementCount : word;
    Placements     : TPiecePlacements;  {Verteld op welke offsets de rotaties passen}
  end;

  TSolveOptions = record
    OmtrekGesloten   : boolean;
    Disassemble      : boolean;
    AllowDoubles     : boolean;
    SaveSolutions    : boolean;
    ScanForPlacement : boolean;
  end;

  TStukjesRange = 1..MaxStukjes;
  AlleStukjesPositiesType = array [1..MaxStukjes] of TInt3D;

  TPuzRegistry = class(TRegistry)
    FirstTime : boolean;
    LicName   : string;
    LicKey    : string;

    constructor Create;
    destructor  Destroy; override;
  end;

  TPuzUserRegistry = class(TRegistry)
    FirstTime : boolean;

    constructor Create;
    destructor  Destroy; override;
  end;

var
  PuzReg  : TPuzRegistry;
  UserReg : TPuzUserRegistry;

procedure InitPuzDef;
procedure DonePuzDef;

{Roteer de opgeven coordinaten in een van de 23 (0..24) mogelijkheden}

function GetLicenceKeyValue(Name,Key : string) : integer;
function ValidKey(Name,Key : string) : boolean;
function DemoMode : boolean;

implementation

procedure InitPuzDef;
begin
  PuzReg  := TPuzRegistry.Create;
  UserReg := TPuzUserRegistry.Create;
end;

procedure DonePuzDef;
begin
  FreeAndNil(PuzReg );
  FreeAndNil(UserReg);
end;

function GetLicenceKeyValue(Name,Key : string) : integer;
var
  Tel : integer;
begin
  Result := 0;
  if (length(Name)<4) or
     (length(Key)<>8) then
    exit;
  Name := UpperCase(trim(Name));
  for tel := length(Name) downto 1 do
    if Name[tel]=' ' then
      delete(Name,tel,1);
  Key  := UpperCase(trim(Key ));
  for tel := 1 to 123 do
    Result := Result*byte(Name[tel mod length(Name)+1])+((byte(Key[tel mod length(Key)+1]) shl 2) xor tel);
  if Result <0 then
    Result := Result*-3;
  while Result > 5000 do
    Result := Result div 19;
end;


function ValidKey(Name,Key : string) : boolean;
begin
  Result := (GetLicenceKeyValue(Name,Key) div 5)=75;
end;

function DemoMode : boolean;
begin
  Result := not ValidKey(LicenceName,LicenceKey);
end;

{ TPuzRegistry }

constructor TPuzRegistry.Create;
const
  RegistryKey = '\Software\KMN\PuzzleSolver3D';
begin
  inherited Create;

  RootKey := HKey_Local_Machine; // Section to look for within the registry
  if not OpenKey(RegistryKey,False) then
  begin
    FirstTime := true;
    CreateKey(RegistryKey);
    if not OpenKey(RegistryKey,False) then
      fail;
  end;

  LicenceName := ReadString('LicenceName');
  LicenceKey  := ReadString('LicenceKey' );
end;

destructor TPuzRegistry.Destroy;
begin
  inherited Destroy;
end;

{ TPuzUserRegistry }

constructor TPuzUserRegistry.Create;
const
  RegistryKey = '\Software\PuzzleSolver3D';
begin
  inherited Create;

  RootKey := HKey_Current_User; // Section to look for within the registry
  if not OpenKey(RegistryKey,False) then
  begin
    FirstTime := true;
    CreateKey(RegistryKey);
    if not OpenKey(RegistryKey,False) then
      fail;
  end;
end;

destructor TPuzUserRegistry.Destroy;
begin
  inherited Destroy;
end;

end.

