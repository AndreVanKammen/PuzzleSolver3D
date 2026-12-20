unit AKGraphics;

interface

uses
  Windows;

function GetAKAngle(var P : TPoint) : Real;
{Maakt een angle aan de hand van quadranten 0..1.99 1e quadrant enz.
 Deze is niet linear om tijd te besparen. 7 0 1
                                          6 + 2
                                          5 4 3 }

procedure Inc2D(Var A,B : TPoint);
procedure Dec2D(Var A,B : TPoint);

implementation

procedure Inc2D(Var A,B : TPoint);
begin
  inc(A.X,B.X);
  inc(A.Y,B.Y);
end;

procedure Dec2D(Var A,B : TPoint);
begin
  dec(A.X,B.X);
  dec(A.Y,B.Y);
end;


function GetAKAngle(var P : TPoint) : Real;
{Maakt een angle aan de hand van quadranten 0..1.99 1e quadrant enz.
 Deze is niet linear om tijd te besparen. 7 0 1
                                          6 + 2
                                          5 4 3 }
begin
  with P do
  if X>0 then
  begin
    if Y>0 then
    begin
      if Y>X then
        Result := (X/Y)
      else
        Result := 2-(Y/X);
    end
    else
    begin
      if X>-Y then
        Result := 2+(-Y/X)
      else
        Result := 4-(X/-Y);
    end;
  end
  else
  begin
    if Y<0 then
    begin
      if -Y>-X then
        Result := 4+(X/Y)
      else
        Result := 6-(Y/X);
    end
    else
    begin
      if (X=0) and (Y=0) then
        Result := 0
      else
        if -X>Y then
          Result := 6+(Y/-X)
        else
          Result := 8-(-X/Y);
    end;
  end;
end;


end.
