unit AKTypes;

interface

type
  TInt3DField = SmallInt;
  TInt3D = packed record
    X,Y,Z,Filler : TInt3DField;
  end;
  PInt3D = ^TInt3D;
  TByteArr = packed array[0..65000] of byte;
  PByteArr = ^TByteArr;
  PObject3DRecord = ^TObject3DRecord;
  TObject3DRecord = record
    Max      : TInt3D;
    Data     : PByteArr;
  end;

  TTransformAction = (taMirror,taMove,taRotate,taResize);

function GetDataPos(const M,I : TInt3D) : smallint;
function GetDataSize(var I : TInt3D) : word;
function GetXYZFromDataPos(var Max : TInt3D; DataPos : integer) : TInt3D;

function Check3DMarginWithOffset(var Max : TInt3D;
                                     Of1 : TInt3D;
                                 var Of2 : TInt3D) : boolean;
procedure Inc3d(Var A : TInt3D; const B : TInt3D);
procedure Dec3d(Var A : TInt3D; const B : TInt3D);
procedure DoRot(R : byte; I : TInt3D; var O,M : TInt3D);

procedure FreeObjData(var ObjData: TObject3DRecord);
procedure GetObjData(var ObjData: TObject3DRecord);
procedure ClearObjData(var ObjData : TObject3DRecord);
function  CheckObjLimit(I,M : TInt3D) : boolean;
procedure Copy3DObj(var ObjData1,ObjData2 : TObject3DRecord);

function  Trim3DObject(var ObjData  : TObject3DRecord) : boolean;

function  Count3DObjectFragments(var ObjData  : TObject3DRecord) : integer;
procedure Force3DObjectColor(var ObjData  : TObject3DRecord; Color : integer);

procedure Transform3DObject(var ObjData  : TObject3DRecord;
                                Action   : TTransformAction;
                                Axis     : byte;
                                pX,pY,pZ : SmallInt);
implementation

procedure Transform3DObject(var ObjData  : TObject3DRecord;
                                Action   : TTransformAction;
                                Axis     : byte;
                                pX,pY,pZ : SmallInt);
var
  PosVoor : TInt3D;
  PosNa   : TInt3D;
  X,Y,Z   : SmallInt;
  TMPData : TObject3DRecord;
  TmpMax  : TInt3D;
begin
  Copy3DObj(ObjData,TmpData);

  if Action=taResize then
  begin
    FreeObjData(ObjData);

    ObjData.Max.X := pX;
    ObjData.Max.Y := pY;
    ObjData.Max.Z := pZ;

    GetObjData(ObjData);
  end
  else
    ClearObjData(ObjData);

  if Action=taRotate then
    DoRot(Axis,PosVoor,PosVoor,ObjData.Max);
  for X := 0 to TMPData.Max.X-1 do
    for Y := 0 to TMPData.Max.Y-1 do
      for Z := 0 to TMPData.Max.Z-1 do
      begin
        PosVoor.X := X;
        PosVoor.Y := Y;
        PosVoor.Z := Z;
        case Action of
          taMirror:
          begin
            PosNa := PosVoor;
            case Axis of
              0: PosNa.X := ObjData.Max.X-X-1;
              1: PosNa.Y := ObjData.Max.Y-Y-1;
              2: PosNa.Z := ObjData.Max.Z-Z-1;
            end;
          end;
          taMove:
          begin
            PosNa.X := X+pX;
            PosNa.Y := Y+pY;
            PosNa.Z := Z+pZ;
          end;
          taRotate:
          begin
            TmpMax := TMPData.Max;
            DoRot(Axis,PosVoor,PosNa,TmpMax);
          end;
          taResize:
          begin
            PosNa := PosVoor;
          end;
        end;
        if CheckObjLimit(PosNa,ObjData.Max) then
          ObjData.Data[GetDataPos(ObjData.Max,PosNa)] := TMPData.Data[GetDataPos(TMPData.Max,PosVoor)];
      end;

  FreeObjData(TMPData);
end;

procedure Force3DObjectColor(var ObjData  : TObject3DRecord; Color : integer);
var
  tel : integer;
begin
  if (Color<>0) then
    for tel := 0 to GetDataSize(ObjData.Max)-1 do
      if ObjData.Data[tel]<>0 then
        ObjData.Data[tel] := Color;
end;

function Count3DObjectFragments(var ObjData  : TObject3DRecord) : integer;
var
  TMPData      : TObject3DRecord;
  X,Y,Z        : SmallInt;
  Pos          : TInt3D;

  procedure ScanConnection(Pos : TInt3D);
  begin
    {Zitten we nog in de puzzel te kijken}
    if CheckObjLimit(Pos,ObjData.Max) then
    begin
      {Bevat deze een blokje?}
      if ObjData.Data[GetDataPos(ObjData.Max,Pos)] <> 0 then
      {Hebben we deze nog niet gehad}
      if TMPData.Data[GetDataPos(ObjData.Max,Pos)] = 0 then
      begin
        {Deze zetten en z'n vriendjes zoeken en markeren}
        TMPData.Data[GetDataPos(ObjData.Max,Pos)] := Result;
        {Recursief zoeken}
        inc(Pos.X,1); ScanConnection(Pos);
        dec(Pos.X,2); ScanConnection(Pos);
        inc(Pos.X);

        inc(Pos.Y,1); ScanConnection(Pos);
        dec(Pos.Y,2); ScanConnection(Pos);
        inc(Pos.Y);

        inc(Pos.Z,1); ScanConnection(Pos);
        dec(Pos.Z,2); ScanConnection(Pos);
        inc(Pos.Z);
      end;
    end
  end;

begin
  Result := 0;
  TmpData.Max := ObjData.Max;
  GetObjData(TMPData);
  fillchar(TMPData.Data^,GetDataSize(ObjData.Max),0);

  for X := 0 to ObjData.Max.X-1 do
    for Y := 0 to ObjData.Max.Y-1 do
      for Z := 0 to ObjData.Max.Z-1 do
      begin
        Pos.X := X;
        Pos.Y := Y;
        Pos.Z := Z;
        {Bevat deze een blokje?}
        if ObjData.Data[GetDataPos(ObjData.Max,Pos)]<>0 then
          {Hebben we deze nog niet gehad dan is het een nieuw stukje}
          if TMPData.Data[GetDataPos(ObjData.Max,Pos)] = 0 then
          begin
            inc(Result);
            ScanConnection(Pos);
          end;
      end;

  FreeObjData(TMPData);
end;

function Trim3DObject(var ObjData  : TObject3DRecord) : boolean;
var
  X,Y,Z   : SmallInt;
  Pos     : TInt3D;
  PosMin  : TInt3D;
  PosMax  : TInt3D;
begin
  Result := false;
  PosMin.X := ObjData.Max.X;
  PosMin.Y := ObjData.Max.Y;
  PosMin.Z := ObjData.Max.Z;
  fillchar(PosMax,SizeOf(PosMax),0);

  for X := 0 to ObjData.Max.X-1 do
    for Y := 0 to ObjData.Max.Y-1 do
      for Z := 0 to ObjData.Max.Z-1 do
      begin
        Pos.X := X;
        Pos.Y := Y;
        Pos.Z := Z;
        if ObjData.Data[GetDataPos(ObjData.Max,Pos)]<>0 then
        begin
          Result := true;
          if Pos.X>PosMax.X then PosMax.X := Pos.X;
          if Pos.Y>PosMax.Y then PosMax.Y := Pos.Y;
          if Pos.Z>PosMax.Z then PosMax.Z := Pos.Z;

          if Pos.X<PosMin.X then PosMin.X := Pos.X;
          if Pos.Y<PosMin.Y then PosMin.Y := Pos.Y;
          if Pos.Z<PosMin.Z then PosMin.Z := Pos.Z;
        end;
      end;

   if Result then
   begin
     inc(PosMax.X);
     inc(PosMax.Y);
     inc(PosMax.Z);

     if (PosMin.X<>0) or
        (PosMin.Y<>0) or
        (PosMin.Z<>0) then
     begin
       Transform3DObject(ObjData,taMove,0,-PosMin.X,-PosMin.Y,-PosMin.Z);
       PosMax.X := PosMax.X-PosMin.X;
       PosMax.Y := PosMax.Y-PosMin.Y;
       PosMax.Z := PosMax.Z-PosMin.Z;
     end;

     if (PosMax.X<>ObjData.Max.X) or
        (PosMax.Y<>ObjData.Max.Y) or
        (PosMax.Z<>ObjData.Max.Z) then
       Transform3DObject(ObjData,taResize,0,PosMax.X,PosMax.Y,PosMax.Z);
  end;
end;

procedure FreeObjData(var ObjData : TObject3DRecord);
begin
  if assigned(ObjData.Data) then
  begin
    FreeMem(ObjData.Data,GetDataSize(ObjData.Max));
    ObjData.Data := nil;
  end;
end;

procedure GetObjData(var ObjData : TObject3DRecord);
begin
  GetMem(ObjData.Data,GetDataSize(ObjData.Max));
  fillchar(ObjData.Data^,GetDataSize(ObjData.Max),0);
end;

procedure Copy3DObj(var ObjData1,ObjData2 : TObject3DRecord);
begin
  ObjData2.Max := ObjData1.Max;
  GetObjData(ObjData2);
  move(ObjData1.Data^,
       ObjData2.Data^,
       GetDataSize(ObjData1.Max));
end;

procedure ClearObjData(var ObjData : TObject3DRecord);
begin
  fillchar(ObjData.Data^,GetDataSize(ObjData.Max),0);
end;

function CheckObjLimit(I,M : TInt3D) : boolean;
begin
  Result := (I.X<M.X) and (I.X>=0) and
            (I.Y<M.Y) and (I.Y>=0) and
            (I.Z<M.Z) and (I.Z>=0);
end;

function GetDataPos(const M,I : TInt3D) : smallint;
begin
  GetDataPos := (M.X*(M.Y*I.Z+I.Y))+I.X;
end;

function GetXYZFromDataPos(var Max : TInt3D; DataPos : integer) : TInt3D;
begin
  with Result do
  begin
    X := DataPos mod Max.X;
    DataPos := DataPos div Max.X;
    Y := DataPos mod Max.Y;
    Z := DataPos div Max.Y;
  end;
end;

function GetDataSize(var I : TInt3D) : word;
begin
  GetDataSize := I.X*I.Y*I.Z;
end;

procedure Inc3d(Var A : TInt3D; const B : TInt3D);
begin
  inc(A.X,B.X);
  inc(A.Y,B.Y);
  inc(A.Z,B.Z);
end;

procedure Dec3d(Var A : TInt3D; const B : TInt3D);
begin
  dec(A.X,B.X);
  dec(A.Y,B.Y);
  dec(A.Z,B.Z);
end;

procedure DoRot(R : byte; I : TInt3D; var O,M : TInt3D);
{
  Roteer de opgeven coordinaten in een van de 23 (0..24) mogelijkheden
}

  procedure SW(var A,B : TInt3DField);
  var
    C : TInt3DField;
  begin
    C := B;
    B := A;
    A := C;
  end;

  procedure Rot(R : byte; var Xi,Yi,Xo,Yo,Xm,Ym : TInt3DField);
  begin
    case R of
      1 : begin Xo :=          Xi; Yo :=          Yi;            end;
      2 : begin Xo := pred(Ym)-Yi; Yo :=          Xi; sw(Xm,Ym); end;
      3 : begin Xo := pred(Xm)-Xi; Yo := pred(Ym)-Yi;            end;
      4 : begin Xo :=          Yi; Yo := pred(Xm)-Xi; sw(Xm,Ym); end;
    end;
  end;

begin
  if R >19 then
    inc(R,4);
  case R mod 4 of
    0: rot(1,I.X,I.Y,O.X,O.Y,M.X,M.Y);
    1: rot(2,I.X,I.Y,O.X,O.Y,M.X,M.Y);
    2: rot(3,I.X,I.Y,O.X,O.Y,M.X,M.Y);
    3: rot(4,I.X,I.Y,O.X,O.Y,M.X,M.Y);
  end;
  O.Z := I.Z;
  R := R div 4;
  case R mod 4 of
    0: rot(1,O.Y,O.Z,I.Y,I.Z,M.Y,M.Z);
    1: rot(2,O.Y,O.Z,I.Y,I.Z,M.Y,M.Z);
    2: rot(3,O.Y,O.Z,I.Y,I.Z,M.Y,M.Z);
    3: rot(4,O.Y,O.Z,I.Y,I.Z,M.Y,M.Z);
  end;
  I.X := O.X;
  R := R div 4;
  case R mod 4 of
    0: rot(1,I.Z,I.X,O.Z,O.X,M.Z,M.X);
    1: rot(2,I.Z,I.X,O.Z,O.X,M.Z,M.X);
    2: rot(3,I.Z,I.X,O.Z,O.X,M.Z,M.X);
    3: rot(4,I.Z,I.X,O.Z,O.X,M.Z,M.X);
  end;
  O.Y := I.Y;
end;

function Check3DMarginWithOffset(var Max : TInt3D;
                                     Of1 : TInt3D;
                                 var Of2 : TInt3D) : boolean;
begin
  inc3D(Of1,Of2);
  Result := (Of1.X>0) and (Of1.X<Max.X) and
            (Of1.Y>0) and (Of1.Y<Max.Y) and
            (Of1.Z>0) and (Of1.Z<Max.Z);
end;

end.

