Unit Dptekpuz;

{
  A.v.Kammen 92-03-28
}

interface

Uses
{  OPcrt,}
{  AkGraph,}
  DPBlokU,
  Unt3D;
{  Graph;}

type
  PuzzelStukType    = array[1..2,1..2,1..6] of byte;
  PuzzelVerzameling = array[1..6] of PuzzelStukType;

var
  OffsetPuzzelStuk : byte;
  Opscherm : PuzzelVerzameling;
  St : array[1..6] of boolean;

procedure TekenPuzzelInit;

procedure TekenPuzzel;

procedure TekenPuzzelDone;
procedure StandaardInstellingen;

implementation

procedure TekenPuzzelInit;
begin
{  OpenGrafischScherm(SuperVGA,-1);}
  Init3D;
end;

Procedure ScanPuzzelStuk(Nr : byte);
Var
  PX,PY,PZ : byte;
  OPS : byte;
begin
  OPS := OffsetPuzzelStuk;
  for PX := 1 to 2 do
    for PY := 1 to 2 do
      for PZ := 1 to 6 do
      begin
        if (OpScherm[Nr,PX,PY,PZ]=1) then
        case Nr of
          1 : AddBlok(  PZ -4     ,  PY -2 -OPS,3-PX -2     );
          2 : AddBlok(7-PZ -4     ,3-PY -2 +OPS,3-PX -2     );

          3 : AddBlok(3-PX -2     ,  PZ -4     ,  PY -2 -OPS);
          4 : AddBlok(3-PX -2     ,7-PZ -4     ,3-PY -2 +OPS);

          5 : AddBlok(  PY -2 -OPS,3-PX -2     ,  PZ -4     );
          6 : AddBlok(3-PY -2 +OPS,3-PX -2     ,7-PZ -4     );
        end;
      end;
end;

procedure TekenDiePuzzelMaar;
var
  Tel : byte;
begin
  BlokkenInit;

  for Tel:=1 to 8 do
    if St[Tel] then
      ScanPuzzelStuk(Tel);

  DrawBlokken;

  BlokkenDone;
end;

procedure StandaardInstellingen;
begin
  OffsetPuzzelStuk := 4;
  BlokRotate.X := 720;
  BlokRotate.Y := 720;
  BlokRotate.Z := 720;

  St[1] := true;
(*
  St[2] := false;
  St[3] := false;
  St[4] := false;
  St[5] := false;
  St[6] := false;
*)
  St[2] := true;
  St[3] := true;
  St[4] := true;
  St[5] := true;
  St[6] := true;
end;

procedure TekenPuzzel;
var
  Overnieuw,
  Einde : boolean;

begin
  TekenDiePuzzelMaar;
(*
  StandaardInstellingen;

  Einde     := false;
  Overnieuw := true;
  Repeat
    if overnieuw then
      TekenDiePuzzelMaar;

    Overnieuw := false;

    with BlokRotate do
      case ReadKey of
        '!' : St[1] := not St[1];
        '@' : St[2] := not St[2];
        '#' : St[3] := not St[3];
        '$' : St[4] := not St[4];
        '%' : St[5] := not St[5];
        '^' : St[6] := not St[6];
        '1' : dec(OffsetPuzzelStuk);
        '3' : inc(OffsetPuzzelStuk);

        '2' : dec(X,15);
        '8' : inc(X,15);

        '4' : dec(Y,15);
        '6' : inc(Y,15);

        '7' : dec(Z,15);
        '9' : inc(Z,15);

        '5' : StandaardInstellingen;

        #13 : Overnieuw := true;

        'Q',#27 : Einde := true;
      end;
  until Einde;
*)
end;

procedure TekenPuzzelDone;
begin
  {SluitGrafischScherm;}
end;

end.