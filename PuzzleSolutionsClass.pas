unit PuzzleSolutionsClass;

interface

uses
  SysUtils,

  Classes,
  contnrs,

  AKEDitRaster,

  AKTypes,
  PuzzDef;

type
  TOplossingPos = array[1..MaxStukjes] of TPiecePlacement;

  TOplPos = array[1..65000] of AlleStukjesPositiesType;
  POplPos = ^TOplPos;

  ShuifNuType = array[1..MaxStukjes div 2] of byte;
  SchuifEntType = record
    Verpl  : TInt3D;      {De verplaatsing}
    Count  : byte;        {Aantal stukken wat verplaatst moet worden}
    Pieces : ShuifNuType; {Stukindexen van de stukken die verplaatst moeten worden}
  end;

  TOplShift = array[1..65000] of SchuifEntType;
  POplShift = ^TOplShift;

  TSolutionPos = record
    OplCount : word;      {Aantal stappen}
    OplPos   : POplPos;   {Absolute positie}
    OplShift : POplShift; {Relatieve verplaatsing}
  end;

  TPuzzleSolution = class
    SolObj : TObject3DRecord; {De positie in een object}
    OplPos : TOplossingPos;   {De positie in uitdrukking van rotatie en placement van elk suk}
    SolPos : TSolutionPos;    {Hoe moet ie uit elkaar}


    constructor Create(var pOplPos : TOplossingPos;
                       var pSolObj : TObject3DRecord;
                       var pSolPos : TSolutionPos    );

{    constructor CreateFromStream(Stream : TStream);}

    function CheckIfSameObject(var pSolObj: TObject3DRecord): boolean;
    destructor  Destroy; override;
    function GetOplInfoStr : string;
  private
    OplInfoStr : string;

    procedure MakePosFromShifts;
  end;

  TPuzzleSolutions = class(TObjectList)
    procedure Add(var pOplPos : TOplossingPos;
                  var pSolObj : TObject3DRecord;
                  var pSolPos : TSolutionPos    );

    function CheckIfAlreadyInSolutions(var pSolObj: TObject3DRecord): boolean;
    procedure Sort;
  end;

implementation

function TPuzzleSolution.GetOplInfoStr : string;
var
  LastTel,Tel : integer;
begin
  if OplInfoStr='' then
  begin
    LastTel := 1;
    for tel := 2 to SolPos.OplCount do
      with SolPos.OplShift[tel].Verpl do
        if (abs(X)>30) or (abs(Y)>30) or (abs(Z)>30) then
        begin
          OplInfoStr := OplInfoStr+IntToStr(Tel-LastTel)+'-';
          LastTel := Tel;
        end;
    OplInfoStr := copy(OplInfoStr,1,length(OplInfoStr)-1);
  end;
  Result := OplInfoStr;
end;

{ TPuzzleSolution }
function TPuzzleSolutions.CheckIfAlreadyInSolutions(var pSolObj: TObject3DRecord) : boolean;
var
  CopyObj : TObject3DRecord;
  rot     : integer;

  function CheckInList : boolean;
  var
    tel : integer;
  begin
    result := false;
    for tel := 0 to pred(Count) do
      if TPuzzleSolution(Items[tel]).CheckIfSameObject(CopyObj) then
      begin
        result := true;
        exit;
      end;
   end;

begin
  result := false;
  if Count=0 then
    exit;
  CopyObj.Max := pSolObj.Max;
  GetObjData(CopyObj);
  for rot := 0 to 23 do
  begin
    System.move(pSolObj.Data^,CopyObj.Data^,GetDataSize(pSolObj.Max));

    {Roteren}
    Transform3DObject(CopyObj,taRotate,rot,0,0,0);
    if (CopyObj.Max.X = pSolObj.Max.X) and
       (CopyObj.Max.Y = pSolObj.Max.Y) and
       (CopyObj.Max.Z = pSolObj.Max.Z) then
    begin
      if CheckInList then
      begin
        result := true;
        FreeObjData(CopyObj);
        exit;
      end;

      {Spiegelen}
      Transform3DObject(CopyObj,taMirror,1,0,0,0);
      if CheckInList then
      begin
        result := true;
        FreeObjData(CopyObj);
        exit;
      end;
    end;
  end;
  FreeObjData(CopyObj);
end;

constructor TPuzzleSolution.Create(var pOplPos : TOplossingPos;
                                   var pSolObj: TObject3DRecord;
                                   var pSolPos: TSolutionPos);
var
  CompCount : integer;

  procedure SetCompCount(var I : TInt3D);
  begin
    I.X := I.X*(CompCount+1);
    I.Y := I.Y*(CompCount+1);
    I.Z := I.Z*(CompCount+1);
  end;

begin
  inherited Create;

  OplPos := pOplPos;
  SolPos.OplCount := pSolPos.OplCount;
(*Hoeft niet meer vanwege nieuwe slimmere disassembly engine
  {Haal dubbele moves eruit}
  CompCount := 0;
  for tel := pSolPos.OplCount downto 2 do
  begin
    if CompareMem(@pSolPos.OplShift^[tel],
                  @pSolPos.OplShift^[tel-1],
                  SizeOf(TInt3D)+1+pSolPos.OplShift^[tel].Count) then
    begin
      inc(CompCount);
      move(pSolPos.OplShift^[tel],
           pSolPos.OplShift^[tel-1],
           succ(pSolPos.OplCount-tel)*SizeOf(SchuifEntType));
      dec(SolPos.OplCount)
    end
    else
    begin
      SetCompCount(pSolPos.OplShift^[tel].Verpl);
      CompCount := 0;
    end;
  end;

  if CompCount<>0 then
    SetCompCount(pSolPos.OplShift^[1].Verpl);
*)
  GetMem(SolPos.OplShift,SolPos.OplCount*SizeOf(SchuifEntType));
  if SolPos.OplCount<>0 then
  begin
    move(pSolPos.OplShift^,SolPos.OplShift^,SolPos.OplCount*SizeOf(SchuifEntType));
    MakePosFromShifts;
  end;
{  GetMem(SolPos.OplPos,SolPos.OplCount*SizeOf(AlleStukjesPositiesType));
  move(pSolPos.OplPos^,SolPos.OplPos^,SolPos.OplCount*SizeOf(pSolPos.OplPos[1]));}

  Copy3DObj(pSolObj,SolObj);
end;

function TPuzzleSolution.CheckIfSameObject(var pSolObj: TObject3DRecord) : boolean;
var
  PieceIndexer : array[1..MaxStukjes] of byte;
  Kleur : byte;
  tel   : integer;
begin
  result := false;
  if (SolObj.Max.X = pSolObj.Max.X) and
     (SolObj.Max.Y = pSolObj.Max.Y) and
     (SolObj.Max.Z = pSolObj.Max.Z) then
  begin
    fillchar(PieceIndexer,SizeOf(PieceIndexer),0);
    for tel := 0 to pred(GetDataSize(pSolObj.Max)) do
    begin
      Kleur := SolObj.Data^[tel];
      if (Kleur<=MaxStukjes) and (Kleur>0) then
      begin
        if PieceIndexer[Kleur]=0 then
          PieceIndexer[Kleur] := pSolObj.Data^[tel]
        else
          if PieceIndexer[Kleur] <> pSolObj.Data^[tel] then
            exit;
      end
      else
        SolObj.Data^[tel] := Kleur;
    end;
    result := true;
  end;
end;

procedure TPuzzleSolution.MakePosFromShifts;
var
  Tel,Tel2 : integer;
begin
  GetMem(SolPos.OplPos,SolPos.OplCount*SizeOf(AlleStukjesPositiesType));
  fillchar(SolPos.OplPos[1],SizeOf(SolPos.OplPos[1]),0);
  for Tel := 2 to SolPos.OplCount do
  begin
    SolPos.OplPos[Tel] := SolPos.OplPos[Tel-1];

    with SolPos.OplShift[Tel] do
      for tel2 := 1 to Count do
        inc3D(SolPos.OplPos[Tel,Pieces[tel2]],Verpl);
  end;
end;

destructor TPuzzleSolution.Destroy;
begin
  FreeMem(SolPos.OplPos,SolPos.OplCount*SizeOf(AlleStukjesPositiesType));
  FreeObjData(SolObj);
  inherited;
end;

{ TPuzzleSolutions }

procedure TPuzzleSolutions.Add(var pOplPos : TOplossingPos;
                               var pSolObj : TObject3DRecord;
                               var pSolPos : TSolutionPos);
begin
  inherited Add(TPuzzleSolution.Create(pOplPos,pSolObj,pSolPos));
end;

function PuzzleDifficultySort(Item1, Item2: Pointer): Integer;
begin
  Result := TPuzzleSolution(Item1).SolPos.OplCount - TPuzzleSolution(Item2).SolPos.OplCount;
end;

procedure TPuzzleSolutions.Sort;
begin
  inherited Sort(PuzzleDifficultySort);
end;

end.
