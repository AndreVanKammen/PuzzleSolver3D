Unit Unt3D;

{ Update : 92-04-11 }

Interface

uses
  Windows;

Type
{  Punt2D = Record
    X,Y   : smallint;
  End;}

  Punt3D = packed Record
    X,Y,Z : integer;
  End;

  AsType = (Xas,Yas,Zas);

  HetMoetNouEenmaal = Array[0..4500] Of smallint;
  T3DMatrix = array[1..3] of Punt3D;

Var
  Sinus     : HetMoetNouEenmaal;
  Cosinus   : HetMoetNouEenmaal;
{  Centrum3D : Punt2D;}

Procedure Init3D;

Procedure Conv3D2D(var P3D : Punt3D;
                   Var P2D : TPoint);
Procedure Rotate3D( Var P    : Punt3D;
                        RotAs   : AsType;
                        Hoek : Word    );
Procedure Move3D( Var P        : Punt3D;
                      dX,dY,dZ : smallint);

procedure Init3DMatrix(var Matrix : T3DMatrix);
procedure Rotate3DMatrix( Var Matrix : T3DMatrix;
                              RotAs  : AsType;
                              Hoek   : Word    );
procedure Rotate3DMatrix2( Var Matrix : T3DMatrix;
                               RotAs  : AsType;
                               Hoek   : Word    );
function Apply3DMatrix( Var P      : Punt3D;
                        Var Matrix : T3DMatrix) : Punt3D;
function SwapMatrix(Var Matrix : T3DMatrix) : T3DMatrix;

Implementation

Var
  HX,HY : LongInt;

Procedure Init3D;
begin
{  Centrum3D.X := GetMaxX Div 2;
  Centrum3D.Y := GetMaxY Div 2;}
end;

Procedure Conv3D2D(var P3D : Punt3D;
                   Var P2D : TPoint);
Begin
  With P3D Do
  Begin
    HX := X;
    HY := Y;
    HX := longint(HX)*5000 div (5000+Z);
    HY := longint(HY)*5000 div (5000+Z);
    P2D.X := {Centrum3D.X+}HX div 4;
    P2D.Y := {Centrum3D.Y+}HY div 4;
  End;
End;

Procedure Rotate3D( Var P     : Punt3D;
                        RotAs : AsType;
                        Hoek  : Word    );
Var
  T : smallint;

Begin
(*
  With P Do
  Begin
    Case RotAs Of
      Xas : Begin
              T := (longint(Y) * Cosinus[Hoek] Div 30000) - (longint(Z) * Sinus[Hoek] Div 30000);
              Z := (longint(Z) * Cosinus[Hoek] Div 30000) + (longint(Y) * Sinus[Hoek] Div 30000);
              Y := T;
            End;
      Yas : Begin
              T := (longint(X) * Cosinus[Hoek] Div 30000) + (longint(Z) * Sinus[Hoek] Div 30000);
              Z := (longint(Z) * Cosinus[Hoek] Div 30000) - (longint(X) * sinus[Hoek] Div 30000);
              X := T;
            End;
      Zas : Begin
              T := (longint(Y) * Cosinus[Hoek] Div 30000) + (longint(X) * Sinus[Hoek] Div 30000);
              X := (longint(X) * Cosinus[Hoek] Div 30000) - (longint(Y) * Sinus[Hoek] Div 30000);
              Y := T;
            End;
    End;
  End;
*)
  With P Do
  Begin
    Case RotAs Of
      Xas : Begin
              T := round(Y * Cos(Hoek/1800*pi) - Z * Sin(Hoek/1800*pi));
              Z := round(Z * Cos(Hoek/1800*pi) + Y * Sin(Hoek/1800*pi));
              Y := T;
            End;
      Yas : Begin
              T := round(X * Cos(Hoek/1800*pi) + Z * Sin(Hoek/1800*pi));
              Z := round(Z * Cos(Hoek/1800*pi) - X * sin(Hoek/1800*pi));
              X := T;
            End;
      Zas : Begin
              T := round(Y * Cos(Hoek/1800*pi) + X * Sin(Hoek/1800*pi));
              X := round(X * Cos(Hoek/1800*pi) - Y * Sin(Hoek/1800*pi));
              Y := T;
            End;
    End;
  End;
End;

procedure Init3DMatrix(var Matrix : T3DMatrix);
begin
  fillchar(Matrix,SizeOf(Matrix),0);
  Matrix[1].X := 30000;
  Matrix[2].Y := 30000;
  Matrix[3].Z := 30000;
end;

procedure Rotate3DMatrix( Var Matrix : T3DMatrix;
                            RotAs  : AsType;
                            Hoek   : Word    );
begin
  Rotate3D( Matrix[1],RotAs,Hoek);
  Rotate3D( Matrix[2],RotAs,Hoek);
  Rotate3D( Matrix[3],RotAs,Hoek);
end;

function SwapMatrix(Var Matrix : T3DMatrix) : T3DMatrix;
begin
  Result[1].X:=Matrix[1].X;   Result[2].X:=Matrix[1].Y;   Result[3].X:=Matrix[1].Z;
  Result[1].Y:=Matrix[2].X;   Result[2].Y:=Matrix[2].Y;   Result[3].Y:=Matrix[2].Z;
  Result[1].Z:=Matrix[3].X;   Result[2].Z:=Matrix[3].Y;   Result[3].Z:=Matrix[3].Z;
end;

procedure Rotate3DMatrix2( Var Matrix : T3DMatrix;
                               RotAs  : AsType;
                               Hoek   : Word    );
begin
  Matrix := SwapMatrix(Matrix);
  Rotate3D( Matrix[1],RotAs,Hoek);
  Rotate3D( Matrix[2],RotAs,Hoek);
  Rotate3D( Matrix[3],RotAs,Hoek);
  Matrix := SwapMatrix(Matrix);
end;

function Apply3DMatrix( Var P      : Punt3D;
                        Var Matrix : T3DMatrix) : Punt3D;
begin
  Result.X := Matrix[1].X*P.X div 30000+ Matrix[1].Y*P.Y div 30000+ Matrix[1].Z*P.Z div 30000;
  Result.Y := Matrix[2].X*P.X div 30000+ Matrix[2].Y*P.Y div 30000+ Matrix[2].Z*P.Z div 30000;
  Result.Z := Matrix[3].X*P.X div 30000+ Matrix[3].Y*P.Y div 30000+ Matrix[3].Z*P.Z div 30000;
end;

Procedure Move3D( Var P        : Punt3D;
                      dX,dY,dZ : smallint);
Begin
  With P Do
  Begin
    X := X+dX;
    Y := Y+dY;
    Z := Z+dZ;
  End;
End;

Procedure KalkSinus;
Var
  Hoek : Word;
Begin
  For Hoek:=0 To 4500 Do
  begin
    Sinus[Hoek] := Trunc(Sin((Hoek/1800)*Pi)*30000);
    Cosinus[Hoek] := Trunc(Cos((Hoek/1800)*Pi)*30000);
  end;
End;

Begin
  KalkSinus;
  { Bereken sinus en cosinus }
End.