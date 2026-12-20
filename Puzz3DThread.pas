unit Puzz3DThread;
{.$DEFINE SHOWVECTORS}

interface

uses
  Windows, Forms, WinTypes, WinProcs, Graphics, Classes, SysUtils, Controls, extCtrls,

  stdctrls,
  AKOpenGL,

  PuzzDef,
  Unt3D,

  SortList,
  AKVarLink,
  AKTypes,
  AKColors,
  AKGraphics,
  AkEditRaster;

const
  TextureNr   : integer = 0;
  TextureList : TImageList = nil;
  UseColor    : boolean = true;
  UseLight    : boolean = true;
  UseTextures : boolean = false;
  BlokSizeMin = 30;
  BlokSizeMax = 700;
  MaxTextures = 128;
  MaxVlakken = PuzzelMaxX*PuzzelMaxY*PuzzelMaxZ*6;
  HighlightGridIndex = MaxStukjes+1;
  HighlightGridBackIndex = {65532;}MaxStukjes+2;
  HighLightDrawIndex = {65533;}MaxStukjes+3;
  {OpenGl constanten}
  lightposition : array[0..3] of GLfloat = (0, 0, 20000, 1.0);
  lightambient  : array[0..3] of GLfloat = (0.2, 0.2, 0.2, 1.0);
  lightdiffuse  : array[0..3] of GLfloat = (0.9, 0.9, 0.9, 1.0);

type
  TFace = 1..6;
  TDrawLine = array[1..4] of boolean;
  VlakType = packed array[1..4] of TPoint;
  VlakRecord = record
    Next  : pointer;
    ZPos  : LongInt;
    OX,OY,OZ : LongInt;
    Kleur : longint;
    Face  : TFace;
    Vlak  : VlakType;
    DrawLine : TDrawLine;
  end;

  TStomComponentOmGetDeviceContextUitTeVoeren = class(TControl)
    function GetDevContext : HDC;
  public
    property OnResize;
  end;

  TMouseOverPiece = procedure(PieceNr : integer) of object;
  TVlakSet = set of 1..7;

  TPieceColor = array[TStukjesRange] of longint;
  T3DPuzzelDraw = class(TThread)
  private
    {OpenGL vars}
    MatDiffuse : array[0..3] of GLfloat;
    Textures   : array[0..MaxTextures] of GLuint;
    TexturesCreated : boolean;
    DoOpenGL   : boolean;

    { Private declarations }
    RC     : HGLRC;
    WinDC  : HDC;
    DrawDC : HDC;
    MemDC  : HDC;
    MemBM  : HBitmap;
    OldBM  : HBitmap;

    LastWidth     : integer;
    LastHeight    : integer;

    InTekenPuzzel : boolean;

    Vlakken      : ^SortedList;
    VlakRecPtr   : pointer;
    VlakData     : array[1..MaxVlakken] of VlakRecord;
    VlakCount    : longint;
    MaxObjValues : TInt3D;

    StukPos1     : AlleStukjesPositiesType;
    StukPos2     : AlleStukjesPositiesType;
    ShowMode     : boolean;
    OpenEdge     : integer;
    NogInPuzzel  : array[1..MaxStukjes] of boolean;
    CheckSize    : array[1..MaxStukjes] of boolean;

    MaxX,MaxY,
    MinX,MinY     : integer;

    Max3DDist     : integer;
    LastMax3DDist : integer;
    LastZoomIn    : boolean;
    ZoomFinished  : boolean;

    OurControl : TControl;
    NewControl : TControl;
    FEditLink  : TEditRaster;

    OurObj        : TObject3DRecord;
    OurObjData    : pointer;
    NextObj       : PObject3DRecord;
{    OurNextObjData: pointer;}
    Obj           : PObject3DRecord;

    PrevObj       : pointer;

    FHighLightDraw       : Boolean;
    FHighLightGrid       : Boolean;

    HoldAnitmation  : boolean;
    AnimationOnHold : boolean;

    XCenter,
    YCenter       : integer;
    Width         : integer;
    Height        : integer;

    LastMousePiece : integer;
    CurrentMousePiece : integer;
    FOnMouseOverPiece: TMouseOverPiece;

    SpeedFactor : integer;

    MoveAngles : array[1..3] of TPoint;
{$IFDEF SHOWVECTORS}
    MoveStart  : TPoint;
    Line1,Line2: TPoint;
{$ENDIF}
    RotationMatrix : T3dMatrix;

    NewStukPos1   : AlleStukjesPositiesType;
    NewStukPos2   : AlleStukjesPositiesType;

    procedure UpdateOurControl;
    procedure AddBlock(Raster : integer; pX,pY,pZ : Real; Kl : longint; VlakSet : TVlakSet);
    function  Transform3D2D(var P3D : Punt3d; Var P2D : TPoint) : boolean;
    procedure UpdateMemBM;
    procedure UpdateForNextFrame;
    procedure TekenVlak(var Vlak: VlakType; Kleur, Face: integer; var DrawLine : TDrawLine);
    procedure FormResize(Sender: TObject);
    procedure SetEditLink(const Value: TEditRaster);
    procedure EditUpdate(Sender: TObject);
    procedure DoUpdate;
    procedure ResumeAnimation;
    procedure SuspendAnimation;
    procedure SetOnMouseOverPiece(const Value: TMouseOverPiece);
    procedure SetMoveAngles(X, Y, Z: integer);
    procedure LoadOpenGLTextures;
    procedure SwitchOpenGL;
    procedure DeleteOpenGLTextures;

  public
    FramesPerSecond     : integer;
    LastFramesPerSecond : integer;
    MemoDePemo : TMemo;

    St            : array[1..MaxStukjes] of boolean;
    ShowSelected  : array[1..MaxStukjes] of boolean;

    StukDelta     : integer;
    SetStukDelta  : boolean;

    DoRedraw      : integer;

    BlokRotate    : Punt3D;
{    DoShowMode    : boolean;}

    BlokSize      : TIntegerLinkVar;

    DoOpenGLLinkVar : TBooleanLinkVar;

    HighLightDraw : TBooleanLinkVar;
    HighLightGrid : TBooleanLinkVar;
    DrawEdge      : TBooleanLinkVar;
    PuzOpenEdge   : TBooleanLinkVar;
    LineDrawing   : TBooleanLinkVar;

    RotateX       : TIntegerLinkVar;
    RotateY       : TIntegerLinkVar;
    RotateZ       : TIntegerLinkVar;

    RotateSpeedX  : TIntegerLinkVar;
    RotateSpeedY  : TIntegerLinkVar;
    RotateSpeedZ  : TIntegerLinkVar;

    AutoRotateX   : TBooleanLinkVar;
    AutoRotateY   : TBooleanLinkVar;
    AutoRotateZ   : TBooleanLinkVar;

    AutoZoom      : TBooleanLinkVar;

    AnimatedChanges : TBooleanLinkVar;

    BorderWidth : integer;

    DoDrawEdge    : integer;
    CurrentMouseX : integer;
    CurrentMouseY : integer;
    MouseOverView : boolean;
    RightMouseDown: boolean;
    LockPieceAndAngle : boolean;

    StukDeltaSlowOut : boolean;

    NewRotationMatrix : T3dMatrix;

    constructor Create(pControl : TControl);
    destructor  Destroy; override;

    procedure   CheckMouseOverPiece(Force : boolean = false);

    procedure   ResetPositions;
    procedure   SetTheNextObj(pNextObj : PObject3DRecord);
    procedure   SetNewPos(var SP1,SP2 : AlleStukjesPositiesType);

    procedure   SetControl(pControl : TControl);
    function    GetMove(MoveXY: TPoint; var Angle, Length: integer): boolean;
    procedure   DoMove(var Move: TInt3D; Angle, Length: integer);

    property EditLink : TEditRaster read FEditLink write SetEditLink;
    property OnMouseOverPiece : TMouseOverPiece read FOnMouseOverPiece write SetOnMouseOverPiece;

  protected
    procedure Execute; override;
    procedure TekenPuzzelOpnieuw;
  end;

type
  RGBA = packed record
    R,G,B,A : byte;
  end;
//function GetPieceNrFromColor(Color : longint) : integer;

implementation

function CheckIfCoordinatesInPolygon(var Points; X,Y : Integer) : boolean;
var
  PointArray  : packed array[1..4] of TPoint absolute Points;
  Tel1,Tel2   : integer;
  XGroter     : boolean;
  XKleiner    : boolean;
  YKleiner    : boolean;
  YGroter     : boolean;
  X1,Y1,X2,Y2 : ^integer;
begin
  XKleiner := false;
  YKleiner := false;
  XGroter  := false;
  YGroter  := false;
  X1 := @PointArray[1].X;
  Y1 := @PointArray[1].Y;
  for tel1 := 1 to 4 do
  begin
    if (X1^>X) then XGroter := true else XKleiner := true;
    if (Y1^>Y) then YGroter := true else YKleiner := true;
    inc(longint(X1),SizeOf(TPoint));
    inc(longint(Y1),SizeOf(TPoint));
  end;
  if not XKleiner or
     not YKleiner or
     not XGroter  or
     not YGroter  then
  begin
    Result := false;
    exit;
  end;

  XKleiner := false;
  XGroter  := false;

  X1 := @PointArray[1].X;
  Y1 := @PointArray[1].Y;
  for tel1 := 1 to 3 do
  begin
    X2 := X1;
    Y2 := Y1;
    for tel2 := succ(Tel1) to 4 do
    begin
      inc(longint(X2),SizeOf(TPoint));
      inc(longint(Y2),SizeOf(TPoint));
      if (Y1^<=Y)<>(Y2^<=Y) then
        if X>=(X1^+((Y-Y1^)*(X2^-X1^)) div (Y2^-Y1^)) then
          XGroter := true
        else
          XKleiner := true;
    end;
    inc(longint(X1),SizeOf(TPoint));
    inc(longint(Y1),SizeOf(TPoint));
  end;

  if XKleiner and
     XGroter  then
    Result := true
  else
    Result := false;
end;

var
  LastColorTable       : array[1..MaxStukjes] of longint;

  Brushes              : array[TStukjesRange,1..3{TFace}] of HBrush;
  Pens                 : array[TStukjesRange,1..2] of HPen;

  TransparantBrush     : HBrush  = 0;
  HighLightGridPen     : HPen    = 0;
  HighLightGridBackPen : HPen    = 0;
  HighLightDrawBrush   : HBrush  = 0;
  HighLightDrawPen     : HPen    = 0;
  BlackBrush           : HBrush  = 0;
  WhiteBrush           : HBrush  = 0;
  SellectedPen         : HPen    = 0;
  BlackPen             : HPen    = 0;
  NullPen              : HPen    = 0;

procedure T3DPuzzelDraw.TekenVlak(var Vlak : VlakType; Kleur,Face : integer; var DrawLine : TDrawLine);
type
  PPoints = ^TPoints;
  TPoints = array[0..0] of TPoint;
var
  tel : byte;
  DrawLines : integer;

  procedure GetMaxX(X : integer);
  begin
    if X>MaxX then
      MaxX := X;
  end;

  procedure GetMaxY(Y : integer);
  begin
    if Y>MaxY then
      MaxY := Y;
  end;

  procedure GetMinX(X : integer);
  begin
    if X<MinX then
      MinX := X;
  end;

  procedure GetMinY(Y : integer);
  begin
    if Y<MinY then
      MinY := Y;
  end;

begin
  if (Kleur>MaxStukjes) or
     (CheckSize[Kleur]) then
  for Tel := 1 to 4 do
  with Vlak[tel] do
  begin
    GetMaxX(X);
    GetMaxY(Y);
    GetMinX(X);
    GetMinY(Y);
  end;

  if Kleur>MaxStukjes then
  begin
    if Kleur=HighLightGridBackIndex then
    begin
      SelectObject(DrawDC,TransparantBrush);
      SelectObject(DrawDC,HighLightGridBackPen);
    end
    else
    if Kleur=HighLightGridIndex then
    begin
      SelectObject(DrawDC,TransparantBrush);
      SelectObject(DrawDC,HighLightGridPen);
    end
    else
    if Kleur=HighLightDrawIndex then
    begin
      SelectObject(DrawDC,HighLightDrawBrush);
      SelectObject(DrawDC,HighLightDrawPen);
      SetBkCOlor(DrawDC,0);
      SetBkMode(DrawDC,TRANSPARENT);
    end;
    Windows.Polygon(DrawDC, PPoints(@Vlak)^, 4);
  end
  else
  begin
//    DrawLines := 0;
    if ST[Kleur] then
    begin
//      DrawLines := 0;
      if LineDrawing.Value then
      begin
        DrawLines := 10;
        SelectObject(DrawDC,WhiteBrush);
        SelectObject(DrawDC,NullPen);
        Windows.Polygon(DrawDC, PPoints(@Vlak)^, 4);
        SelectObject(DrawDC,BlackPen);
      end
      else
      begin
        SelectObject(DrawDC,Brushes[Kleur,((Face-1) mod 3)+1]);

        SelectObject(DrawDC,NullPen);
        Windows.Polygon(DrawDC, PPoints(@Vlak)^, 4);

        if ShowSelected[Kleur] then
        begin
          DrawLines := 10;
          SelectObject(DrawDC,Pens[Kleur,1] {SellectedPen})
        end
        else
        begin
          DrawLines := DoDrawEdge;
          if DrawLines>0 then
            SelectObject(DrawDC,BlackPen)
        end;
      end;
    end
    else
    begin
      DrawLines := 10;
      SelectObject(DrawDC,Pens[Kleur,1]);
    end;

    if DrawLines>0 then
    begin
      DrawLines := BlokSize.Value*(10-DrawLines) div 10;
      if Kleur<=MaxStukjes then
      begin
  //      SelectObject(DrawDC,BlackPen);
        if DrawLine[1] then
        begin
          Windows.MoveToEx(DrawDC,Vlak[1].x+DrawLines,Vlak[1].Y+DrawLines,nil);
          Windows.LineTo(DrawDC,Vlak[2].x-DrawLines,Vlak[2].Y-DrawLines);
        end;
        if DrawLine[2] then
        begin
//          if not DrawLine[1] then
            Windows.MoveToEx(DrawDC,Vlak[2].x+DrawLines,Vlak[2].Y+DrawLines,nil);
          Windows.LineTo(DrawDC,Vlak[3].x-DrawLines,Vlak[3].Y-DrawLines);
        end;
        if DrawLine[3] then
        begin
//          if not DrawLine[2] then
            Windows.MoveToEx(DrawDC,Vlak[3].x+DrawLines,Vlak[3].Y+DrawLines,nil);
          Windows.LineTo(DrawDC,Vlak[4].x-DrawLines,Vlak[4].Y-DrawLines);
        end;
        if DrawLine[4] then
        begin
//          if not DrawLine[3] then
            Windows.MoveToEx(DrawDC,Vlak[4].x+DrawLines,Vlak[4].Y+DrawLines,nil);
          Windows.LineTo(DrawDC,Vlak[1].x-DrawLines,Vlak[1].Y-DrawLines);
        end;
      end;
    end;
  end;

{  if ShowMode then
    Sleep(25);}
end;

function T3DPuzzelDraw.Transform3D2D(var P3D : Punt3d; Var P2D : TPoint) : boolean;
begin
  P3D := Apply3DMatrix(P3D,RotationMatrix);

//  Rotate3D(P3D,Zas,BlokRotate.Z mod 3600);
//  Rotate3D(P3D,Yas,BlokRotate.Y mod 3600);
//  Rotate3D(P3D,Xas,BlokRotate.X mod 3600);

  Result := P3D.Z > -4000;
  if Result then
    Conv3D2D(P3D,P2D)
  else
    fillchar(P2D,SizeOf(P2D),0);
end;

procedure Set4FStruct(var p4F; Color : TColor; Alpha : GLFloat);
var
  Struct4F : array[0..3] of GLFloat absolute p4F;
begin
  Struct4F[0] := RGBA(Color).R / 255;
  Struct4F[1] := RGBA(Color).G / 255;
  Struct4F[2] := RGBA(Color).B / 255;
  Struct4F[3] := Alpha;
end;

procedure T3DPuzzelDraw.AddBlock(Raster : integer; pX,pY,pZ : Real; Kl : longint; VlakSet : TVlakSet);
type
  TTextCoords = record
    X,Y : integer;
  end;
  Punt3DPtr = ^Punt3D;
var
  DiffLight : array[0..3] of GLFloat;
  B2D : array[1..8] of TPoint;
  B3D : array[1..8] of Punt3D;

  OB3D : array[1..6,1..4] of Punt3D;

  T2D : array[1..8] of TTextCoords;
  B3DOX,
  B3DOY,
  B3DOZ : integer;
  BSX,BSXN : word;
  BSY,BSYN : word;
  BSZ,BSZN : word;
  Tel    : word;
  Tel2   : word;
  X,Y,Z : integer;
  DiagonalEdgeSize : integer;
  PieceGap         : integer;

  procedure SwapTextCoords(I1,I2 : integer);
  var
    Tmp : TTextCoords;
  begin
    Tmp     := T2D[I1];
    T2D[I1] := T2D[I2];
    T2D[I2] := tmp;
  end;

(* Teken kubus in vlakken *)
  procedure TekenKubus;

    procedure AddVlak(Kl,Fc : integer; P1,P2,P3,P4 : Byte; pDrawLine1,pDrawLine2,pDrawLine3,pDrawLine4 : boolean);
    var
      Vect1    : TPoint;
      Vect2    : TPoint;
      AngleDif : Real;

      function CheckXIn(X : integer) : boolean;
      begin
        Result := (X>-200) and (X<(Width+200));
      end;

      function CheckYIn(Y : integer) : boolean;
      begin
        Result := (Y>-200) and (Y<(Height+200));
      end;

    begin
      Vect1 := B2D[P2];
      dec(Vect1.X,B2D[P1].X);
      dec(Vect1.Y,B2D[P1].Y);

      Vect2 := B2D[P3];
      dec(Vect2.X,B2D[P1].X);
      dec(Vect2.Y,B2D[P1].Y);
      AngleDif := GetAKAngle(Vect2)-GetAKAngle(Vect1);

      if (Kl < MaxStukjes) and not ST[Kl] then
        Fc := 1;

      if (AngleDif>=4) or ((AngleDif<0) and (AngleDif>=-4)) then
      begin
        if Kl=HighlightGridIndex then
          Kl := HighlightGridBackIndex
        else
{          if (Kl < MaxStukjes) and not ST[Kl] then
            Fc := 2
          else}
            exit;
      end;

      inc(VlakCount);
      with VlakData[VlakCount] do
      begin
        DrawLine[1] := pDrawLine1;
        DrawLine[2] := pDrawLine2;
        DrawLine[3] := pDrawLine3;
        DrawLine[4] := pDrawLine4;
        ZPos := -(B3D[P1].Z + B3D[P2].Z + B3D[P3].Z + B3D[P4].Z);
        OX   := B3DOX;
        OY   := B3DOY;
        OZ   := B3DOZ;
        Kleur := KL;
        if (Kl <= MaxStukjes) and ST[Kl] then
          Face  := (Fc shl 1)-Raster
        else
          Face  := Fc;
        Vlak[1] := B2D[P1];
        Vlak[2] := B2D[P2];
        Vlak[3] := B2D[P3];
        Vlak[4] := B2D[P4];
        if not DoOpenGL then
          if (CheckXIn(Vlak[1].X) and
              CheckYIn(Vlak[1].Y)   ) or
             (CheckXIn(Vlak[2].X) and
              CheckYIn(Vlak[2].Y)   ) or
             (CheckXIn(Vlak[3].X) and
              CheckYIn(Vlak[3].Y)   ) or
             (CheckXIn(Vlak[4].X) and
              CheckYIn(Vlak[4].Y)   ) then
            Vlakken.Add(VlakData[VlakCount]);
      end;
    end;

  begin
    {  7       6   }
    {    (3)       }
    {8       5     }
    {     (5)      }
    {(1)     (2)   }
    {   (6)        }
    {  3       2   }
    {    (4)       }
    {4       1     }

    {1-3 Edges
    1-6
    2-5
    2-4
    3-2
    3-6
    4-5
    4-1
    5-3
    5-1
    6-2
    6-4}

    if 1 in VlakSet then {if B3D[4].Z<=B3D[1].Z+MG then} AddVlak(Kl,1, 7,8,4,3,3 in VlakSet,
                                                                               6 in VlakSet,
                                                                               4 in VlakSet,
                                                                               5 in VlakSet);
    if 2 in VlakSet then {if B3D[4].Z>=B3D[1].Z-MG then} AddVlak(Kl,1, 6,2,1,5,5 in VlakSet,
                                                                               4 in VlakSet,
                                                                               6 in VlakSet,
                                                                               3 in VlakSet);

    if 3 in VlakSet then {if B3D[5].Z<=B3D[1].Z+MG then} AddVlak(Kl,2, 6,5,8,7,2 in VlakSet,
                                                                               6 in VlakSet,
                                                                               1 in VlakSet,
                                                                               5 in VlakSet);
    if 4 in VlakSet then {if B3D[5].Z>=B3D[1].Z-MG then} AddVlak(Kl,2, 2,3,4,1,5 in VlakSet,
                                                                               1 in VlakSet,
                                                                               6 in VlakSet,
                                                                               2 in VlakSet);

    if 5 in VlakSet then {if B3D[2].Z<=B3D[1].Z+MG then} AddVlak(Kl,3, 6,7,3,2,3 in VlakSet,
                                                                               1 in VlakSet,
                                                                               4 in VlakSet,
                                                                               2 in VlakSet);
    if 6 in VlakSet then {if B3D[2].Z>=B3D[1].Z-MG then} AddVlak(Kl,3, 5,1,4,8,2 in VlakSet,
                                                                               4 in VlakSet,
                                                                               1 in VlakSet,
                                                                               3 in VlakSet);
  end;

  procedure CreateRotatedNormal(X,Y,Z : GLFLoat);
  var
    P3D : Punt3D;
  begin
    P3D.X := trunc(X*30000);
    P3D.Y := trunc(Y*30000);
    P3D.Z := trunc(Z*30000);
    P3D := Apply3DMatrix(P3D,RotationMatrix);

    glNormal3f(P3D.X/30000,
               P3D.Y/30000,
               P3D.Z/30000);
  end;

var
  Dist3D : integer;
  NoLight : boolean;
  
begin
  if (Kl>MaxStukjes) or
     (CheckSize[Kl]) then
  begin
    Dist3D := trunc((pX*pX)+(pY*pY)+(pZ*pZ));
    if Dist3D>Max3DDist then
      Max3DDist := Dist3D;
  end;

  X  := round(pX * BlokSize.Value);
  Y  := round(pY * BlokSize.Value);
  Z  := round(pZ * BlokSize.Value);
  if (MaxObjValues.X and 1=1) then
  begin
    BSX := BlokSize.Value div 2;
    BSXN:= BlokSize.Value div 2;
  end
  else
  begin
    BSX := BlokSize.Value;
    BSXN:= 0;
  end;

  if (MaxObjValues.Y and 1=1) then
  begin
    BSY := BlokSize.Value div 2;
    BSYN:= BlokSize.Value div 2;
  end
  else
  begin
    BSY := BlokSize.Value;
    BSYN:= 0;
  end;

  if (MaxObjValues.Z and 1=1) then
  begin
    BSZ := BlokSize.Value div 2;
    BSZN:= BlokSize.Value div 2;
  end
  else
  begin
    BSZ := BlokSize.Value;
    BSZN:= 0;
  end;

  dec(BSX,OpenEdge);
  dec(BSY,OpenEdge);
  dec(BSZ,OpenEdge);

//  if 6 in VlakSet then dec(BSZ,3);
//  if 4 in VlakSet then dec(BSY,3);
//  if 2 in VlakSet then dec(BSX,3);
  B3D[1].X := X + BSX;    B3D[1].Y := Y + BSY;  B3D[1].Z := Z + BSZ;
  B3D[2].X := X + BSX;    B3D[2].Y := Y + BSY;  B3D[2].Z := Z - BSZN;  {  7      6   }
  B3D[3].X := X - BSXN;   B3D[3].Y := Y + BSY;  B3D[3].Z := Z - BSZN;  {8      5     }
  B3D[4].X := X - BSXN;   B3D[4].Y := Y + BSY;  B3D[4].Z := Z + BSZ;   {             }
  B3D[5].X := X + BSX;    B3D[5].Y := Y - BSYN; B3D[5].Z := Z + BSZ;   {             }
  B3D[6].X := X + BSX;    B3D[6].Y := Y - BSYN; B3D[6].Z := Z - BSZN;  {  3      2   }
  B3D[7].X := X - BSXN;   B3D[7].Y := Y - BSYN; B3D[7].Z := Z - BSZN;  {4      1     }
  B3D[8].X := X - BSXN;   B3D[8].Y := Y - BSYN; B3D[8].Z := Z + BSZ;

  B3DOX := B3D[1].X;
  B3DOY := B3D[1].Y;
  B3DOZ := B3D[1].Z;
  For Tel := 1 to 8 do
  begin
    if not Transform3D2D(B3D[Tel],B2D[Tel]) then
      exit;

    B2D[Tel].X := B2D[Tel].X*Height div 780;
    B2D[Tel].Y := B2D[Tel].Y*Height div 780;
    inc(B2D[Tel].X,XCenter);
    Inc(B2D[Tel].Y,YCenter);
  end;
  TekenKubus;

  if DoOpenGL then
  begin
    BSX := BSX*10;
    BSY := BSY*10;
    BSZ := BSZ*10;
    BSXN := BSXN*10;
    BSYN := BSYN*10;
    BSZN := BSZN*10;
    X := X*10;
    Y := Y*10;
    Z := Z*10;

    B3D[1].X := X + BSX;    B3D[1].Y := Y + BSY;  B3D[1].Z := Z + BSZ;
    B3D[2].X := X + BSX;    B3D[2].Y := Y + BSY;  B3D[2].Z := Z - BSZN;  {  7      6   }
    B3D[3].X := X - BSXN;   B3D[3].Y := Y + BSY;  B3D[3].Z := Z - BSZN;  {8      5     }
    B3D[4].X := X - BSXN;   B3D[4].Y := Y + BSY;  B3D[4].Z := Z + BSZ;   {             }
    B3D[5].X := X + BSX;    B3D[5].Y := Y - BSYN; B3D[5].Z := Z + BSZ;   {             }
    B3D[6].X := X + BSX;    B3D[6].Y := Y - BSYN; B3D[6].Z := Z - BSZN;  {  3      2   }
    B3D[7].X := X - BSXN;   B3D[7].Y := Y - BSYN; B3D[7].Z := Z - BSZN;  {4      1     }
    B3D[8].X := X - BSXN;   B3D[8].Y := Y - BSYN; B3D[8].Z := Z + BSZ;

    OB3D[1,1] := B3D[7];
    OB3D[1,2] := B3D[8];
    OB3D[1,3] := B3D[4];
    OB3D[1,4] := B3D[3];

    OB3D[2,1] := B3D[5];
    OB3D[2,2] := B3D[6];
    OB3D[2,3] := B3D[2];
    OB3D[2,4] := B3D[1];

    OB3D[3,1] := B3D[7];
    OB3D[3,2] := B3D[6];
    OB3D[3,3] := B3D[5];
    OB3D[3,4] := B3D[8];

    OB3D[4,1] := B3D[1];
    OB3D[4,2] := B3D[2];
    OB3D[4,3] := B3D[3];
    OB3D[4,4] := B3D[4];

    OB3D[5,1] := B3D[6];
    OB3D[5,2] := B3D[7];
    OB3D[5,3] := B3D[3];
    OB3D[5,4] := B3D[2];

    OB3D[6,1] := B3D[8];
    OB3D[6,2] := B3D[5];
    OB3D[6,3] := B3D[1];
    OB3D[6,4] := B3D[4];

    {  7       6   }
    {    (3)       }
    {8       5     }
    {     (5)      }
    {(1)     (2)   }
    {   (6)        }
    {  3       2   }
    {    (4)       }
    {4       1     }

    if ((Kl <= MaxStukjes) and (not ST[Kl] or (DoDrawEdge>0))) then
    begin
      PieceGap         := BlokSize.Value div 5;
      DiagonalEdgeSize := BlokSize.Value*DoDrawEdge div 18;
    end
    else
    begin
      PieceGap         := 0;
      DiagonalEdgeSize := 0;
    end;

    if (kl=HighLightDrawIndex) then
    begin
      DiagonalEdgeSize := 6{-BlokSize.Value div 8};
      PieceGap         := -3;
    end;

    if (Kl <= MaxStukjes) and St[Kl] then
    begin
      glEnable(GL_CULL_FACE);
      NoLight := ShowSelected[Kl] or not UseLight;
    end
    else
    begin
      glDisable(GL_CULL_FACE);
      NoLight := true;
    end;

    if DiagonalEdgeSize<>0 then
    begin
        if 1 in VlakSet then {5621 right side}
        begin
          for tel := 1 to 4 do
            inc(OB3D[1,Tel].X,PieceGap);
          inc(OB3D[3,1].X,DiagonalEdgeSize);
          inc(OB3D[3,4].X,DiagonalEdgeSize);
          inc(OB3D[4,3].X,DiagonalEdgeSize);
          inc(OB3D[4,4].X,DiagonalEdgeSize);
          inc(OB3D[5,2].X,DiagonalEdgeSize);
          inc(OB3D[5,3].X,DiagonalEdgeSize);
          inc(OB3D[6,1].X,DiagonalEdgeSize);
          inc(OB3D[6,4].X,DiagonalEdgeSize);
        end;

        if 2 in VlakSet then {5621 right side}
        begin
          for tel := 1 to 4 do
            dec(OB3D[2,Tel].X,PieceGap);
          dec(OB3D[3,2].X,DiagonalEdgeSize);
          dec(OB3D[3,3].X,DiagonalEdgeSize);
          dec(OB3D[4,1].X,DiagonalEdgeSize);
          dec(OB3D[4,2].X,DiagonalEdgeSize);
          dec(OB3D[5,1].X,DiagonalEdgeSize);
          dec(OB3D[5,4].X,DiagonalEdgeSize);
          dec(OB3D[6,2].X,DiagonalEdgeSize);
          dec(OB3D[6,3].X,DiagonalEdgeSize);
        end;

        if 3 in VlakSet then {5621 right side}
        begin
          for tel := 1 to 4 do
            inc(OB3D[3,Tel].Y,PieceGap);
          inc(OB3D[1,1].Y,DiagonalEdgeSize);
          inc(OB3D[1,2].Y,DiagonalEdgeSize);
          inc(OB3D[2,1].Y,DiagonalEdgeSize);
          inc(OB3D[2,2].Y,DiagonalEdgeSize);
          inc(OB3D[5,1].Y,DiagonalEdgeSize);
          inc(OB3D[5,2].Y,DiagonalEdgeSize);
          inc(OB3D[6,1].Y,DiagonalEdgeSize);
          inc(OB3D[6,2].Y,DiagonalEdgeSize);
        end;

        if 4 in VlakSet then {5621 right side}
        begin
          for tel := 1 to 4 do
            dec(OB3D[4,Tel].Y,PieceGap);
          dec(OB3D[1,3].Y,DiagonalEdgeSize);
          dec(OB3D[1,4].Y,DiagonalEdgeSize);
          dec(OB3D[2,3].Y,DiagonalEdgeSize);
          dec(OB3D[2,4].Y,DiagonalEdgeSize);
          dec(OB3D[5,3].Y,DiagonalEdgeSize);
          dec(OB3D[5,4].Y,DiagonalEdgeSize);
          dec(OB3D[6,3].Y,DiagonalEdgeSize);
          dec(OB3D[6,4].Y,DiagonalEdgeSize);
        end;

        if 5 in VlakSet then {5621 right side}
        begin
          for tel := 1 to 4 do
            inc(OB3D[5,Tel].Z,PieceGap);
          inc(OB3D[1,1].Z,DiagonalEdgeSize);
          inc(OB3D[1,4].Z,DiagonalEdgeSize);
          inc(OB3D[2,2].Z,DiagonalEdgeSize);
          inc(OB3D[2,3].Z,DiagonalEdgeSize);
          inc(OB3D[3,1].Z,DiagonalEdgeSize);
          inc(OB3D[3,2].Z,DiagonalEdgeSize);
          inc(OB3D[4,2].Z,DiagonalEdgeSize);
          inc(OB3D[4,3].Z,DiagonalEdgeSize);
        end;

        if 6 in VlakSet then {5621 right side}
        begin
          for tel := 1 to 4 do
            dec(OB3D[6,Tel].Z,PieceGap);
          dec(OB3D[1,2].Z,DiagonalEdgeSize);
          dec(OB3D[1,3].Z,DiagonalEdgeSize);
          dec(OB3D[2,1].Z,DiagonalEdgeSize);
          dec(OB3D[2,4].Z,DiagonalEdgeSize);
          dec(OB3D[3,3].Z,DiagonalEdgeSize);
          dec(OB3D[3,4].Z,DiagonalEdgeSize);
          dec(OB3D[4,1].Z,DiagonalEdgeSize);
          dec(OB3D[4,4].Z,DiagonalEdgeSize);
        end;
    end;

    {Z en Y zijn in openGL andersom geimplementeerd dan in mijn 3D engine}
    for tel := 1 to 6 do
      for tel2 := 1 to 4 do
      begin
        OB3D[Tel,Tel2] := Apply3DMatrix(OB3D[Tel,Tel2],RotationMatrix);
        OB3D[Tel,Tel2].Z := -OB3D[Tel,Tel2].Z;
        OB3D[Tel,Tel2].Y := -OB3D[Tel,Tel2].Y;
      end;

    if TexturesCreated then
    begin
      T2D[1].X := 1; T2D[1].Y := 0;    {   10      11}
      T2D[2].X := 0; T2D[2].Y := 0;    {00      01   }
      T2D[3].X := 0; T2D[3].Y := 1;    {             }
      T2D[4].X := 1; T2D[4].Y := 1;    {             }
      T2D[5].X := 0; T2D[5].Y := 1;    {   01      00}
      T2D[6].X := 1; T2D[6].Y := 1;    {11      10   }
      T2D[7].X := 1; T2D[7].Y := 0;
      T2D[8].X := 0; T2D[8].Y := 0;

      if (trunc(pX) and 1)=0 then
      begin
        SwapTextCoords(7,6);
        SwapTextCoords(8,5);
        SwapTextCoords(4,1);
        SwapTextCoords(3,2);
      end;
      if (trunc(pY) and 1)=0 then
      begin
        SwapTextCoords(7,3);
        SwapTextCoords(6,2);
        SwapTextCoords(5,1);
        SwapTextCoords(8,4);
      end;
      if (trunc(pZ) and 1)=0 then
      begin
        SwapTextCoords(8,7);
        SwapTextCoords(5,6);
        SwapTextCoords(1,2);
        SwapTextCoords(4,3);
      end;
      glBindTexture(GL_TEXTURE_2D, Textures[TextureNr{Kl mod 32+2}]);
    end;

//    else
//      glBindTexture(GL_TEXTURE_2D, $FFFFFFFF); {!!!!! Is dit wel goed??? het werkt wel}

//      glBindTexture(GL_TEXTURE_2D, $FFFF);
//     glBindTexture(GL_TEXTURE_2D, textures[Kl mod 31]);
//    glMaterialfv(GL_FRONT, GL_SPECULAR, @DiffLight);
//    glColorMaterial(GL_FRONT, GL_EMISSION);
//    glColorMaterial(GL_FRONT, GL_SPECULAR);
//    glMaterialfv(GL_FRONT, GL_DIFFUSE, @DiffLight);
(*
    begin
      GlEnable(GL_BLEND);
      glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
      Set4FStruct(DiffLight,ColorTable[Kl mod MaxStukjes],0.5);
      glMaterialfv(GL_FRONT, GL_DIFFUSE, @DiffLight);
      Set4FStruct(DiffLight,ColorTable[Kl mod MaxStukjes],0.5);
      glColor4fv(@DiffLight);
      glColorMaterial(GL_FRONT, GL_EMISSION);
    end
    else
*)
    if NoLight then
      glDisable(GL_Lighting)
    else
      glEnable(GL_Lighting);

(*
    begin
      GlDisable(GL_BLEND);
      glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
      Set4FStruct(DiffLight,$FFFFFF7F {ColorTable[Kl mod MaxStukjes]},1.0);
      glMaterialfv(GL_FRONT, GL_DIFFUSE, @DiffLight);
      Set4FStruct(DiffLight,$FFFFFF7F {ColorTable[Kl mod MaxStukjes]},1.0);
      glColor4fv(@DiffLight);
//      glColorMaterial(GL_FRONT, GL_EMISSION);
    end
    else
*)
    if UseColor and (Kl<=MaxStukjes) then
    begin
      Set4FStruct(DiffLight,ColorTable[Kl mod MaxStukjes],1.0);
      glMaterialfv(GL_FRONT, GL_DIFFUSE, @DiffLight);
      Set4FStruct(DiffLight,ColorTable[Kl mod MaxStukjes],1.0);
      glColor4fv(@DiffLight);
    end
    else
    begin
      Set4FStruct(DiffLight,$7F7F7F7F,1.0);
      glMaterialfv(GL_FRONT, GL_DIFFUSE, @DiffLight);
      Set4FStruct(DiffLight,$7F7F7F7F,1.0);
      glColor4fv(@DiffLight);
    end;

    if (kl=HighLightDrawIndex) then
      DiagonalEdgeSize:=0;

    if DiagonalEdgeSize<>0 then
    begin
      if NoLight then
      begin
        Set4FStruct(DiffLight,ColorTable[Kl mod MaxStukjes],0.1);
        glMaterialfv(GL_FRONT, GL_DIFFUSE, @DiffLight);
        glColor4fv(@DiffLight);
      end;
      glBegin(GL_TRIANGLES);
      if [2,4,6] <= VlakSet then
      begin
        CreateRotatedNormal(-1,-1,-1);
        if TexturesCreated then glTexCoord2iv(@T2D[1]); glVertex3iv(@OB3D[2,4]);	// Point 4 (Right)
        if TexturesCreated then glTexCoord2iv(@T2D[1]); glVertex3iv(@OB3D[4,1]);	// Point 1 (Bottom)
        if TexturesCreated then glTexCoord2iv(@T2D[1]); glVertex3iv(@OB3D[6,3]);	// Point 2 (Front)
      end;
      if [2,4,5] <= VlakSet then
      begin
        CreateRotatedNormal(-1,-1,  1);
        if TexturesCreated then glTexCoord2iv(@T2D[2]); glVertex3iv(@OB3D[4,2]);	// Point 4 (Bottom)
        if TexturesCreated then glTexCoord2iv(@T2D[2]); glVertex3iv(@OB3D[2,3]);	// Point 3 (Right)
        if TexturesCreated then glTexCoord2iv(@T2D[2]); glVertex3iv(@OB3D[5,4]);	// Point 4 (Back)
      end;
      if [1,4,5] <= VlakSet then
      begin
        CreateRotatedNormal( 1,-1,  1);
        if TexturesCreated then glTexCoord2iv(@T2D[3]); glVertex3iv(@OB3D[1,4]);	// Point 4 (Left)
        if TexturesCreated then glTexCoord2iv(@T2D[3]); glVertex3iv(@OB3D[4,3]);	// Point 3 (Bottom)
        if TexturesCreated then glTexCoord2iv(@T2D[3]); glVertex3iv(@OB3D[5,3]);	// Point 3 (Back)
      end;
      if [1,4,6] <= VlakSet then
      begin
        CreateRotatedNormal( 1,-1,-1);
        if TexturesCreated then glTexCoord2iv(@T2D[4]); glVertex3iv(@OB3D[1,3]);	// Point 3 (Left)
        if TexturesCreated then glTexCoord2iv(@T2D[4]); glVertex3iv(@OB3D[6,4]);	// Point 1 (Front)
        if TexturesCreated then glTexCoord2iv(@T2D[4]); glVertex3iv(@OB3D[4,4]);	// Point 2 (Bottom)
      end;
      if [2,3,6] <= VlakSet then
      begin
        CreateRotatedNormal(-1, 1,-1);
        if TexturesCreated then glTexCoord2iv(@T2D[5]); glVertex3iv(@OB3D[2,1]);	// Point 1 (Right)
        if TexturesCreated then glTexCoord2iv(@T2D[5]); glVertex3iv(@OB3D[6,2]);	// Point 3 (Front)
        if TexturesCreated then glTexCoord2iv(@T2D[5]); glVertex3iv(@OB3D[3,3]);	// Point 3 (Top)
      end;
      if [2,3,5] <= VlakSet then
      begin
        CreateRotatedNormal(-1, 1, 1);
        if TexturesCreated then glTexCoord2iv(@T2D[6]); glVertex3iv(@OB3D[2,2]);	// Point 2 (Right)
        if TexturesCreated then glTexCoord2iv(@T2D[6]); glVertex3iv(@OB3D[3,2]);	// Point 2 (Top)
        if TexturesCreated then glTexCoord2iv(@T2D[6]); glVertex3iv(@OB3D[5,1]);	// Point 1 (Back)
      end;
      if [1,3,5] <= VlakSet then
      begin
        CreateRotatedNormal( 1, 1, 1);
        if TexturesCreated then glTexCoord2iv(@T2D[7]); glVertex3iv(@OB3D[1,1]);	// Point 1 (Left)
        if TexturesCreated then glTexCoord2iv(@T2D[7]); glVertex3iv(@OB3D[5,2]);	// Point 2 (Back)
        if TexturesCreated then glTexCoord2iv(@T2D[7]); glVertex3iv(@OB3D[3,1]);	// Point 1 (Top)
      end;
      if [1,3,6] <= VlakSet then
      begin
        CreateRotatedNormal( 1, 1,-1);
        if TexturesCreated then glTexCoord2iv(@T2D[8]); glVertex3iv(@OB3D[1,2]);	// Point 2 (Left)
        if TexturesCreated then glTexCoord2iv(@T2D[8]); glVertex3iv(@OB3D[3,4]);	// Point 4 (Top)
        if TexturesCreated then glTexCoord2iv(@T2D[8]); glVertex3iv(@OB3D[6,1]);	// Point 4 (Front)
      end;
      glEnd;
    end;
(*
    246=1
    245=2
    145=3
    146=4
    236=5
    235=6
    135=7
    136=8
*)
//    if TexturesCreated then
//      glEnable(GL_TEXTURE_2D);
    if (Kl=HighLightGridIndex) or
       (Kl=HighLightDrawIndex) then
      glPolygonMode(GL_FRONT_AND_BACK,GL_LINE)
    else
      glPolygonMode(GL_FRONT_AND_BACK,GL_FILL);

    glBegin(GL_QUADS);
    if (Kl>MaxStukjes) or ST[Kl] then
    begin
      if NoLight then
      begin
        Set4FStruct(DiffLight,ChangeColor(ColorTable[Kl mod MaxStukjes],4),0.1);
        glMaterialfv(GL_FRONT, GL_DIFFUSE, @DiffLight);
        glColor4fv(@DiffLight);
      end;
      if 1 in VlakSet then // Left Face
      begin
        CreateRotatedNormal( 1, 0, 0);
        if TexturesCreated then glTexCoord2iv(@T2D[7]); glVertex3iv(@OB3D[1,1]);	// Point 1 (Left)
        if TexturesCreated then glTexCoord2iv(@T2D[8]); glVertex3iv(@OB3D[1,2]);	// Point 2 (Left)
        if TexturesCreated then glTexCoord2iv(@T2D[4]); glVertex3iv(@OB3D[1,3]);	// Point 3 (Left)
        if TexturesCreated then glTexCoord2iv(@T2D[3]); glVertex3iv(@OB3D[1,4]);	// Point 4 (Left)
      end;
      if 2 in VlakSet then // Right face
      begin
        CreateRotatedNormal(-1, 0, 0);
        if TexturesCreated then glTexCoord2iv(@T2D[5]); glVertex3iv(@OB3D[2,1]);	// Point 1 (Right)
        if TexturesCreated then glTexCoord2iv(@T2D[6]); glVertex3iv(@OB3D[2,2]);	// Point 2 (Right)
        if TexturesCreated then glTexCoord2iv(@T2D[2]); glVertex3iv(@OB3D[2,3]);	// Point 3 (Right)
        if TexturesCreated then glTexCoord2iv(@T2D[1]); glVertex3iv(@OB3D[2,4]);	// Point 4 (Right)
      end;
    end;

    if DiagonalEdgeSize<>0 then
    begin
      if NoLight then
      begin
        Set4FStruct(DiffLight,ChangeColor(ColorTable[Kl mod MaxStukjes],1),0.15);
        glMaterialfv(GL_FRONT, GL_DIFFUSE, @DiffLight);
        glColor4fv(@DiffLight);
      end;
      if [1,3] <= VlakSet then
      begin
        CreateRotatedNormal( 1, 1, 0);
        if TexturesCreated then glTexCoord2iv(@T2D[8]); glVertex3iv(@OB3D[1,2]);	// Point 2 (Left-Top)
        if TexturesCreated then glTexCoord2iv(@T2D[7]); glVertex3iv(@OB3D[1,1]);	// Point 1 (Left-Top)
        if TexturesCreated then glTexCoord2iv(@T2D[7]); glVertex3iv(@OB3D[3,1]);	// Point 4 (Left-Top)
        if TexturesCreated then glTexCoord2iv(@T2D[8]); glVertex3iv(@OB3D[3,4]);	// Point 3 (Left-Top)
      end;
      if [1,4] <= VlakSet then
      begin
        CreateRotatedNormal( 1,-1, 0);
        if TexturesCreated then glTexCoord2iv(@T2D[3]); glVertex3iv(@OB3D[1,4]);	// Point 2 (Left-Bottom)
        if TexturesCreated then glTexCoord2iv(@T2D[4]); glVertex3iv(@OB3D[1,3]);	// Point 1 (Left-Bottom)
        if TexturesCreated then glTexCoord2iv(@T2D[4]); glVertex3iv(@OB3D[4,4]);	// Point 4 (Left-Bottom)
        if TexturesCreated then glTexCoord2iv(@T2D[3]); glVertex3iv(@OB3D[4,3]);	// Point 3 (Left-Bottom)
      end;
      if [2,3] <= VlakSet then
      begin
        CreateRotatedNormal(-1, 1, 0);
        if TexturesCreated then glTexCoord2iv(@T2D[6]); glVertex3iv(@OB3D[2,2]);	// Point 2 (Right-Top)
        if TexturesCreated then glTexCoord2iv(@T2D[5]); glVertex3iv(@OB3D[2,1]);	// Point 1 (Right-Top)
        if TexturesCreated then glTexCoord2iv(@T2D[5]); glVertex3iv(@OB3D[3,3]);	// Point 4 (Right-Top)
        if TexturesCreated then glTexCoord2iv(@T2D[6]); glVertex3iv(@OB3D[3,2]);	// Point 3 (Right-Top)
      end;
      if [2,4] <= VlakSet then
      begin
        CreateRotatedNormal(-1,-1, 0);
        if TexturesCreated then glTexCoord2iv(@T2D[1]); glVertex3iv(@OB3D[2,4]);	// Point 2 (Right-Bottom)
        if TexturesCreated then glTexCoord2iv(@T2D[2]); glVertex3iv(@OB3D[2,3]);	// Point 1 (Right-Bottom)
        if TexturesCreated then glTexCoord2iv(@T2D[2]); glVertex3iv(@OB3D[4,2]);	// Point 4 (Right-Bottom)
        if TexturesCreated then glTexCoord2iv(@T2D[1]); glVertex3iv(@OB3D[4,1]);	// Point 3 (Right-Bottom)
      end;
    end;

    if (Kl>MaxStukjes) or ST[Kl] then
    begin
      if NoLight then
      begin
        Set4FStruct(DiffLight,ChangeColor(ColorTable[Kl mod MaxStukjes],5),0.2);
        glMaterialfv(GL_FRONT, GL_DIFFUSE, @DiffLight);
        glColor4fv(@DiffLight);
      end;
      if 3 in VlakSet then // Top Face
      begin
        CreateRotatedNormal( 0, 1, 0);
        if TexturesCreated then glTexCoord2iv(@T2D[7]); glVertex3iv(@OB3D[3,1]);	// Point 1 (Top)
        if TexturesCreated then glTexCoord2iv(@T2D[6]); glVertex3iv(@OB3D[3,2]);	// Point 2 (Top)
        if TexturesCreated then glTexCoord2iv(@T2D[5]); glVertex3iv(@OB3D[3,3]);	// Point 3 (Top)
        if TexturesCreated then glTexCoord2iv(@T2D[8]); glVertex3iv(@OB3D[3,4]);	// Point 4 (Top)
      end;
      if 4 in VlakSet then // Bottom Face
      begin
        CreateRotatedNormal( 0,-1, 0);
        if TexturesCreated then glTexCoord2iv(@T2D[1]); glVertex3iv(@OB3D[4,1]);	// Point 1 (Bottom)
        if TexturesCreated then glTexCoord2iv(@T2D[2]); glVertex3iv(@OB3D[4,2]);	// Point 4 (Bottom)
        if TexturesCreated then glTexCoord2iv(@T2D[3]); glVertex3iv(@OB3D[4,3]);	// Point 3 (Bottom)
        if TexturesCreated then glTexCoord2iv(@T2D[4]); glVertex3iv(@OB3D[4,4]);	// Point 2 (Bottom)
      end;
    end;

    if DiagonalEdgeSize<>0 then
    begin
      if NoLight then
      begin
        Set4FStruct(DiffLight,ChangeColor(ColorTable[Kl mod MaxStukjes],2),0.25);
        glMaterialfv(GL_FRONT, GL_DIFFUSE, @DiffLight);
        glColor4fv(@DiffLight);
      end;
      if [3,5] <= VlakSet then // Top Face
      begin
        CreateRotatedNormal( 0,  1, 1);
        if TexturesCreated then glTexCoord2iv(@T2D[6]); glVertex3iv(@OB3D[3,2]);	// Point 2 (Top)
        if TexturesCreated then glTexCoord2iv(@T2D[7]); glVertex3iv(@OB3D[3,1]);	// Point 1 (Top)
        if TexturesCreated then glTexCoord2iv(@T2D[7]); glVertex3iv(@OB3D[5,2]);	// Point 4 (Top)
        if TexturesCreated then glTexCoord2iv(@T2D[6]); glVertex3iv(@OB3D[5,1]);	// Point 3 (Top)
      end;
      if [3,6] <= VlakSet then // Top Face
      begin
        CreateRotatedNormal( 0,  1,-1);
        if TexturesCreated then glTexCoord2iv(@T2D[8]); glVertex3iv(@OB3D[3,4]);	// Point 2 (Top)
        if TexturesCreated then glTexCoord2iv(@T2D[5]); glVertex3iv(@OB3D[3,3]);	// Point 1 (Top)
        if TexturesCreated then glTexCoord2iv(@T2D[5]); glVertex3iv(@OB3D[6,2]);	// Point 4 (Top)
        if TexturesCreated then glTexCoord2iv(@T2D[8]); glVertex3iv(@OB3D[6,1]);	// Point 3 (Top)
      end;
      if [4,5] <= VlakSet then // Top Face
      begin
        CreateRotatedNormal( 0, -1, 1);
        if TexturesCreated then glTexCoord2iv(@T2D[3]); glVertex3iv(@OB3D[4,3]);	// Point 1 (Top)
        if TexturesCreated then glTexCoord2iv(@T2D[2]); glVertex3iv(@OB3D[4,2]);	// Point 2 (Top)
        if TexturesCreated then glTexCoord2iv(@T2D[2]); glVertex3iv(@OB3D[5,4]);	// Point 3 (Top)
        if TexturesCreated then glTexCoord2iv(@T2D[3]); glVertex3iv(@OB3D[5,3]);	// Point 4 (Top)
      end;
      if [4,6] <= VlakSet then // Top Face
      begin
        CreateRotatedNormal( 0, -1,-1);
        if TexturesCreated then glTexCoord2iv(@T2D[1]); glVertex3iv(@OB3D[4,1]);	// Point 1 (Top)
        if TexturesCreated then glTexCoord2iv(@T2D[4]); glVertex3iv(@OB3D[4,4]);	// Point 2 (Top)
        if TexturesCreated then glTexCoord2iv(@T2D[4]); glVertex3iv(@OB3D[6,4]);	// Point 3 (Top)
        if TexturesCreated then glTexCoord2iv(@T2D[1]); glVertex3iv(@OB3D[6,3]);	// Point 4 (Top)
      end;
    end;

    if (Kl>MaxStukjes) or ST[Kl] then
    begin
      if NoLight then
      begin
        Set4FStruct(DiffLight,ChangeColor(ColorTable[Kl mod MaxStukjes],6),0.3);
        glMaterialfv(GL_FRONT, GL_DIFFUSE, @DiffLight);
        glColor4fv(@DiffLight);
      end;
      if 5 in VlakSet then // Back Face
      begin
        CreateRotatedNormal( 0, 0, 1);
        if TexturesCreated then glTexCoord2iv(@T2D[6]); glVertex3iv(@OB3D[5,1]);	// Point 1 (Back)
        if TexturesCreated then glTexCoord2iv(@T2D[7]); glVertex3iv(@OB3D[5,2]);	// Point 2 (Back)
        if TexturesCreated then glTexCoord2iv(@T2D[3]); glVertex3iv(@OB3D[5,3]);	// Point 3 (Back)
        if TexturesCreated then glTexCoord2iv(@T2D[2]); glVertex3iv(@OB3D[5,4]);	// Point 4 (Back)
      end;
      if 6 in VlakSet then // Front Face
      begin
        CreateRotatedNormal( 0, 0,-1);
        if TexturesCreated then glTexCoord2iv(@T2D[8]); glVertex3iv(@OB3D[6,1]);	// Point 4 (Front)
        if TexturesCreated then glTexCoord2iv(@T2D[5]); glVertex3iv(@OB3D[6,2]);	// Point 3 (Front)
        if TexturesCreated then glTexCoord2iv(@T2D[1]); glVertex3iv(@OB3D[6,3]);	// Point 2 (Front)
        if TexturesCreated then glTexCoord2iv(@T2D[4]); glVertex3iv(@OB3D[6,4]);	// Point 1 (Front)
      end;
    end;

    if DiagonalEdgeSize<>0 then
    begin
      if NoLight then
      begin
        Set4FStruct(DiffLight,ChangeColor(ColorTable[Kl mod MaxStukjes],3),0.18);
        glMaterialfv(GL_FRONT, GL_DIFFUSE, @DiffLight);
        glColor4fv(@DiffLight);
      end;
      if [5,1] <= VlakSet then // Top Face
      begin
        CreateRotatedNormal( 1, 0, 1);
        if TexturesCreated then glTexCoord2iv(@T2D[3]); glVertex3iv(@OB3D[5,3]);	// Point 2 (Back)
        if TexturesCreated then glTexCoord2iv(@T2D[7]); glVertex3iv(@OB3D[5,2]);	// Point 1 (Back)
        if TexturesCreated then glTexCoord2iv(@T2D[7]); glVertex3iv(@OB3D[1,1]);	// Point 4 (Back)
        if TexturesCreated then glTexCoord2iv(@T2D[3]); glVertex3iv(@OB3D[1,4]);	// Point 3 (Back)
      end;
      if [5,2] <= VlakSet then // Top Face
      begin
        CreateRotatedNormal(-1, 0, 1);
        if TexturesCreated then glTexCoord2iv(@T2D[6]); glVertex3iv(@OB3D[5,1]);	// Point 2 (Back)
        if TexturesCreated then glTexCoord2iv(@T2D[2]); glVertex3iv(@OB3D[5,4]);	// Point 1 (Back)
        if TexturesCreated then glTexCoord2iv(@T2D[2]); glVertex3iv(@OB3D[2,3]);	// Point 4 (Back)
        if TexturesCreated then glTexCoord2iv(@T2D[6]); glVertex3iv(@OB3D[2,2]);	// Point 3 (Back)
      end;
      if [6,1] <= VlakSet then // Top Face
      begin
        CreateRotatedNormal( 1, 0,-1);
        if TexturesCreated then glTexCoord2iv(@T2D[8]); glVertex3iv(@OB3D[6,1]);	// Point 2 (Back)
        if TexturesCreated then glTexCoord2iv(@T2D[4]); glVertex3iv(@OB3D[6,4]);	// Point 1 (Back)
        if TexturesCreated then glTexCoord2iv(@T2D[4]); glVertex3iv(@OB3D[1,3]);	// Point 4 (Back)
        if TexturesCreated then glTexCoord2iv(@T2D[8]); glVertex3iv(@OB3D[1,2]);	// Point 3 (Back)
      end;
      if [6,2] <= VlakSet then // Top Face
      begin
        CreateRotatedNormal(-1, 0,-1);
        if TexturesCreated then glTexCoord2iv(@T2D[1]); glVertex3iv(@OB3D[6,3]);	// Point 2 (Back)
        if TexturesCreated then glTexCoord2iv(@T2D[5]); glVertex3iv(@OB3D[6,2]);	// Point 1 (Back)
        if TexturesCreated then glTexCoord2iv(@T2D[5]); glVertex3iv(@OB3D[2,1]);	// Point 4 (Back)
        if TexturesCreated then glTexCoord2iv(@T2D[1]); glVertex3iv(@OB3D[2,4]);	// Point 3 (Back)
      end;
    end;
    glEnd;
  end;
//  else
//  begin

//  end;
end;

procedure T3DPuzzelDraw.SetMoveAngles(X,Y,Z : integer);
var
  Tel : integer;
  Angles3D : array[1..4] of Punt3D;
  Angles2D : array[1..4] of TPoint;
  BS       : integer;
begin
  BS := (BlokSize.Value div 2);
  Angles3D[1].X := X+BS; Angles3D[1].Y := Y-BS; Angles3D[1].Z := Z-BS;  {  4----1 }
  Angles3D[2].X := X-BS; Angles3D[2].Y := Y+BS; Angles3D[2].Z := Z-BS;  { /|      }
  Angles3D[3].X := X-BS; Angles3D[3].Y := Y-BS; Angles3D[3].Z := Z+BS;  {3 |      }
  Angles3D[4].X := X-BS; Angles3D[4].Y := Y-BS; Angles3D[4].Z := Z-BS;  {  2      }

  for Tel := 1 to 4 do
    Transform3D2D(Angles3D[Tel],Angles2D[Tel]);

  for Tel := 1 to 3 do
  begin
    MoveAngles[Tel] := Angles2D[Tel];
    dec2D(MoveAngles[Tel],Angles2D[4]);
  end;
(*
  windows.TextOutA(DrawDC,100                ,100                ,'O',1);
  windows.TextOutA(DrawDC,100+MoveAngles[1].X,100+MoveAngles[1].Y,'X',1);
  windows.TextOutA(DrawDC,100+MoveAngles[2].X,100+MoveAngles[2].Y,'Y',1);
  windows.TextOutA(DrawDC,100+MoveAngles[3].X,100+MoveAngles[3].Y,'Z',1);
*)
end;

function T3DPuzzelDraw.GetMove(MoveXY: TPoint; var Angle, Length: integer): boolean;
var
  tel           : integer;
  SmallestAngle : integer;
  Length1       : integer;
  Length2       : integer;
  AD            : real;
  SmallestAD    : real;
  Angle1        : real;
  Angle2        : real;

  procedure CheckAD(R : integer);
  begin
    AD := abs(Angle2-Angle1);
    if AD>4 then
      AD := 8-AD;

    if AD<SmallestAD then
    begin
      SmallestAD    := AD;
      SmallestAngle := R;
    end;
  end;

begin
  SmallestAngle := 0;
  SmallestAD := 9;
  Angle1 := GetAKAngle(MoveXY);
(*
  with MoveXY do
    if sqrt(X*X+Y*Y)<5 then
    begin
      Angle := 0;
      Length := 0;
      Result := false;
      exit;
    end;
*)
  Length1 := 0;
  for tel := 1 to 3 do
    with MoveAngles[tel] do
    begin
      Length2 := ((X*X)+(Y*Y));
      if Length2>Length1 then
        Length1 := Length2;
    end;
  Length1 := trunc(sqrt(Length1)) div 4; {Minder dan 1/4 van de langste dan niet meedoen}
  if Length1<5 then
    Length1 := 5;
  for tel := 1 to 3 do
  begin
    with MoveAngles[tel] do
      if sqrt(X*X+Y*Y)<Length1 then
      begin
        MoveAngles[tel].X := 0;
        MoveAngles[tel].Y := 0;
        continue;
      end;

    Angle2 := GetAKAngle(MoveAngles[Tel]);

    CheckAD(Tel);

    Angle2 := Angle2+4;
    if Angle2>=8 then
      Angle2 := Angle2-8;

    CheckAD(-Tel);
  end;

  if abs(SmallestAngle)<>0 then
  with MoveAngles[abs(SmallestAngle)] do
  begin
    Length1 := ((X*X)+(Y*Y));
    Length2 := ((MoveXY.X*MoveXY.X)+(MoveXY.Y*MoveXY.Y));
{$IFDEF SHOWVECTORS}
    if SmallestAngle<0 then
    begin
      Line1.X := X;
      Line1.Y := Y;
    end
    else
    begin
      Line1.X := -X;
      Line1.Y := -Y;
    end;
    Line2.X := -MoveXY.X;
    Line2.Y := -MoveXY.Y;
    DoRedraw := 1;
{$ENDIF}
  end;

  Result := Length2 > Length1;
  if sqrt(Length2/Length1)>0.3 then
  begin
    Length := trunc(sqrt(Length2/Length1));
    Angle  := SmallestAngle;
  end
  else
  begin
    Length := 0;
    Angle  := 0;
  end
end;

procedure T3DPuzzelDraw.DoMove( var Move : TInt3D; Angle,Length : integer);
begin
  case Angle of
     3: dec(Move.Z,Length);
     2: dec(Move.Y,Length);
     1: dec(Move.X,Length);
    -1: inc(Move.X,Length);
    -2: inc(Move.Y,Length);
    -3: inc(Move.Z,Length);
  end;
end;

procedure T3DPuzzelDraw.CheckMouseOverPiece(Force : boolean);
var
  HighestZ : integer;
  MouseOverVlakNr : integer;
  Tel             : integer;
begin
//  if LockPieceAndAngle then
//    exit;
  if not assigned(Vlakken) then
    exit;

  if not Force then
    if InTekenPuzzel then
      exit;

//  fillchar(ShowSelected,SizeOf(ShowSelected),0);

  HighestZ := -2000000000;
  CurrentMousePiece := 0;
  MouseOverVlakNr := 0;
  for tel := 1 to VlakCount do
    with VlakData[tel] do
      if Kleur<=MaxStukjes then
        if ZPos > HighestZ then
          if CheckIfCoordinatesInPolygon(Vlak,CurrentMouseX,CurrentMouseY) then
          begin
            HighestZ := ZPos;
            MouseOverVlakNr := Tel;
          end;

  if MouseOverVlakNr=0 then
    SetMoveAngles(0,0,0)
  else
    with VlakData[MouseOverVlakNr] do
      begin
        CurrentMousePiece := Kleur;
        DoRedraw := 1;
        SetMoveAngles(OX,OY,OZ);
{$IFDEF SHOWVECTORS}
        MoveStart.X := Vlak[1].X;
        MoveStart.Y := Vlak[1].Y;
{$ENDIF}
      end;

//        ShowSelected[CurrentMousePiece] := true;

  if CurrentMousePiece<>LastMousePiece then
  begin
    fOnMouseOverPiece(CurrentMousePiece);
    LastMousePiece := CurrentMousePiece;
    DoRedraw := 1;
  end;
end;

procedure T3DPuzzelDraw.TekenPuzzelOpnieuw;
var
  VlakSet : TVlakSet;
  X,Y,Z : smallint;
//  TX,TY : integer;
  P : word;
  XY: word;
  W : byte;
  tel : byte;
  InPuzzel : array[1..MaxStukjes] of boolean;
{$IFDEF SHOWVECTORS}
  XOff,YOff : integer;
{$ENDIF}

  procedure SetMatDiffuse(R,G,B,A : glFloat);
  begin
    MatDiffuse[0] := R;
    MatDiffuse[1] := G;
    MatDiffuse[2] := B;
    MatDiffuse[3] := A;

    glColor4F(R,G,B,A);
    glMaterialfv(GL_FRONT, GL_DIFFUSE, @matDIFFUSE);
  end;

  procedure DoSetRotations;
//  var
//    Tel : integer;
//    GlMatrix : array[1..4,1..4] of GLFloat;
  begin
(*
    glMatrixMode(GL_MODELVIEW_MATRIX);
    fillchar(glmatrix,SizeOf(glmatrix),0);
    glmatrix[4,3] :=  -50000;
    glmatrix[4,4] :=  1.0;
    for tel := 1 to 3 do
    begin
      glmatrix[1,Tel] :=  RotationMatrix[Tel].X /30000;
      glmatrix[2,Tel] :=  RotationMatrix[Tel].Y /30000;
      glmatrix[3,Tel] :=  RotationMatrix[Tel].Z /30000;
    end;

    for tel := 1 to 3 do
    begin
      glmatrix[Tel,1] := -glmatrix[Tel,1];
//      glmatrix[Tel,3] := -glmatrix[Tel,3];
    end;

    glLoadMatrixf(@GLMatrix);
*)
  end;

  procedure SetLight;
  var
    T        : Punt3D;
  begin
    T.X := 0;
    T.Y := 0;
    T.Z := 290*BlokSize.Value;
{    T := Apply3DMatrix(T,RotationMatrix);}
    lightposition[0] := -T.X;
    lightposition[1] :=  T.Y;
    lightposition[2] :=  T.Z;
    lightposition[3] :=  1.0;
//    glMap2
    glEnable(GL_LIGHTING);
    glLightfv(GL_LIGHT3, GL_AMBIENT, @LightAmbient);				// Setup The Ambient Light
    glLightfv(GL_LIGHT3, GL_DIFFUSE, @LightDiffuse);				// Setup The Diffuse Light
    glLightf( GL_LIGHT3, GL_CONSTANT_ATTENUATION,0.8);
    glLightf( GL_LIGHT3, GL_QUADRATIC_ATTENUATION,0.00000003590 / BlokSize.Value);

    glPushMatrix;

    glRotatef(-30,1,0,0);
    glRotatef( 15,0,1,0);
    glLightfv(GL_LIGHT3, GL_POSITION,@LightPosition);			// Position The Light
    glEnable(GL_LIGHT3);
    glPopMatrix;

  end;

begin
//  if DoRedraw>0 then
//    dec(DoRedraw);

  UpdateForNextFrame;
{  if BlokkenU.CV=Nil then
    exit;}

  if obj=nil then
  begin
    if not DoOpenGL then
      if not ShowMode then
        BitBlt(WinDC,BorderWidth,BorderWidth,Width,Height,DrawDC,0,0,cmSrcCopy);
    exit;
  end;

  if InTekenPuzzel then
    exit;

{  PuzSolveForm.AnimatedLogo.Enabled := true;}

  InTekenPuzzel := true;

  if DoOpenGL then
  begin
    ActivateRenderingContext(WinDC,RC); // make context drawable

    if UseTextures<>TexturesCreated then
    begin
      TexturesCreated := UseTextures;

      if TexturesCreated then
        LoadOpenGLTextures
      else
        DeleteOpenGLTextures;
    end;

    glMatrixMode(GL_MODELVIEW); // activate projection matrix
    glLoadIdentity();							// Reset The View
    glClear(GL_COLOR_BUFFER_BIT or GL_DEPTH_BUFFER_BIT);			// Clear The Screen And The Depth Buffer
    glHint(GL_PERSPECTIVE_CORRECTION_HINT, GL_NICEST);			// Really Nice Perspective Calculations
    if TexturesCreated then
      glEnable(GL_TEXTURE_2D);
//  glEnable(GL_NORMALIZE);						// Enable Texture Mapping
//    glEnable(GL_AUTO_NORMAL);
    glShadeModel(GL_SMOOTH);						// Enable Smooth Shading
    glClearColor(0.0, 0.0, 0.0, 0.5);					// Black Background
    glClearDepth(-1.0);							// Depth Buffer Setup
    glEnable(GL_DEPTH_TEST);						// Enables Depth Testing
    glDepthFunc(GL_GREATER);							// The Type Of Depth Testing To Do

//    glEnable(GL_DEPTH_TEST);						// Enables Depth Testing
//    glDepthFunc(GL_LESS);							// The Type Of Depth Testing To Do
(*
    glLoadIdentity();							// Reset The View
    glClear(GL_COLOR_BUFFER_BIT or GL_DEPTH_BUFFER_BIT);			// Clear The Screen And The Depth Buffer
    glClearDepth(1.0);							// Depth Buffer Setup
//    glDepthRange(-50000,50000);
    glShadeModel(GL_SMOOTH);						// Enable Smooth Shading
//    glShadeModel(GL_FLAT);						// Enable Smooth Shading
    glClearColor(0.0, 0.0, 0.0, 0.5);					// Black Background
    glEnable(GL_DEPTH_TEST);						// Enables Depth Testing
    glDepthFunc(GL_LESS);							// The Type Of Depth Testing To Do
    glHint(GL_PERSPECTIVE_CORRECTION_HINT, GL_NICEST);			// Really Nice Perspective Calculations
*)

    if (width div 2) <> XCenter then
      glRotatef((((width-XCenter*2)*180 div Width) mod 3600) / 10,0,1,0);

    gluLookAt(0,0,50000,0,0,0,0,1,0); // set up a viewer position and view point

    if UseLight then
      SetLight;

    DoSetRotations;

//    glEnable(GL_BLEND);
//    glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
  end;

  //    glLightf(GL_LIGHT1, GL_SPOT_CUTOFF,40);
  //    glLightf(GL_LIGHT2, GL_SPOT_CUTOFF,40);

  (*
      glLightfv(GL_LIGHT1, GL_AMBIENT, @LightAmbient);				// Setup The Ambient Light
      glLightfv(GL_LIGHT1, GL_DIFFUSE, @Light1Diffuse);				// Setup The Diffuse Light


      glPushMatrix;
      glRotatef(10,1,0,0);
      glRotatef(30,0,1,0);
      LightPosition[2] := 80*BlokSize.Value;
      glLightfv(GL_LIGHT1, GL_POSITION,@LightPosition);			// Position The Light
      glPopMatrix;
  *)
  (*
      glLightfv(GL_LIGHT2, GL_AMBIENT, @LightAmbient);				// Setup The Ambient Light
      glLightfv(GL_LIGHT2, GL_DIFFUSE, @Light2Diffuse);				// Setup The Diffuse Light

      glPushMatrix;
      glRotatef( 20,1,0,0);
      glRotatef(-35,0,1,0);
      LightPosition[2] := 90*BlokSize.Value;
      glLightfv(GL_LIGHT2, GL_POSITION,@LightPosition);			// Position The Light
      glPopMatrix;
//      glLightf(GL_LIGHT3, GL_SPOT_CUTOFF,90);
//      glLightf(GL_LIGHT3, GL_SPOT_EXPONENT,15);
//      glLightf(GL_LIGHT3, GL_LINEAR_ATTENUATION,   0.0001);
//      glLightf(GL_LIGHT3, GL_LINEAR_ATTENUATION,   0.000000);
  *)

  MinX := Width;
  MinY := Height;
  MaxX := 0;
  MaxY := 0;
  Max3DDist := 0;

  if assigned(Vlakken) then
  begin
    dispose(Vlakken,Done);
    Vlakken := nil;
  end;
  new(Vlakken,Init(SortLongInt, 0));

  MaxObjValues := Obj^.Max;
  VlakCount := 0;
  bloksize.Value := bloksize.Value and not 1;

  for Tel := 1 to MaxStukjes do
  begin
    NogInPuzzel[Tel] := (abs(StukPos2[Tel].X) < 40) and
                        (abs(StukPos2[Tel].Y) < 40) and
                        (abs(StukPos2[Tel].Z) < 40);
    InPuzzel[Tel] := (abs(StukPos1[Tel].X) < 40) and
                     (abs(StukPos1[Tel].Y) < 40) and
                     (abs(StukPos1[Tel].Z) < 40);


    CheckSize[tel] := InPuzzel[Tel]=NogInPuzzel[Tel];
    if InPuzzel[Tel]<>NogInPuzzel[Tel] then
      if not NogInPuzzel[Tel] then {Hij gaat uit de puzzel}
        InPuzzel[Tel] := StukDelta<>0
      else
        InPuzzel[Tel] := true;
  end;

  P := 0;
  XY := Obj^.Max.Y*Obj^.Max.X;
  if Obj <> Nil then
  for Z := 0 to pred(Obj^.Max.Z) do
    for Y := 0 to pred(Obj^.Max.Y) do
      for X := 0 to pred(Obj^.Max.X) do
      begin
        W := Obj^.Data^[P];
        if boolean(W) and ((W <= MaxStukjes) and InPuzzel[W]) or (W in [HighlightGridIndex,HighlightGridBackIndex,HighLightDrawIndex]) then

{        if boolean(W) and ((W > MaxStukjes) or InPuzzel[W]) then}
        begin
(*          if (((X+Y+Z) and 1)=1) then
            Kleur := ChangeColor(clRed{ TODO : Color }{PuzSolveForm.PS^.StukObj[W].Obj.ObjColor},1)
          else
            Kleur := clRed{PuzSolveForm.PS^.StukObj[W].Obj.ObjColor};

          if not ST[W] then
            Kleur := Kleur or $02000000;*)
{$B-}
          VlakSet := [];
          if (X=0           ) or (Obj^.Data^[P-1         ]<>W) then VlakSet := VlakSet + [1];
          if (X=Obj^.Max.X-1) or (Obj^.Data^[P+1         ]<>W) then VlakSet := VlakSet + [2];
          if (Y=0           ) or (Obj^.Data^[P-Obj^.Max.X]<>W) then VlakSet := VlakSet + [3];
          if (Y=Obj^.Max.Y-1) or (Obj^.Data^[P+Obj^.Max.X]<>W) then VlakSet := VlakSet + [4];
          if (Z=0           ) or (Obj^.Data^[P-XY        ]<>W) then VlakSet := VlakSet + [5];
          if (Z=Obj^.Max.Z-1) or (Obj^.Data^[P+XY        ]<>W) then VlakSet := VlakSet + [6];

          if (W > MaxStukjes) then
            AddBlock((X+Y+Z) and 1,
                    X-Obj^.Max.X div 2,
                    Y-Obj^.Max.Y div 2,
                    Z-Obj^.Max.Z div 2,
                    W,VlakSet)
          else
          if NogInPuzzel[W] then
            AddBlock((X+Y+Z) and 1,
                    X-Obj^.Max.X div 2+((StukPos2[W].X*(100-StukDelta))+(StukPos1[W].X*StukDelta)) / 100,
                    Y-Obj^.Max.Y div 2+((StukPos2[W].Y*(100-StukDelta))+(StukPos1[W].Y*StukDelta)) / 100,
                    Z-Obj^.Max.Z div 2+((StukPos2[W].Z*(100-StukDelta))+(StukPos1[W].Z*StukDelta)) / 100,
                    W,VlakSet)
          else
            AddBlock((X+Y+Z) and 1,
                    X-Obj^.Max.X div 2+((StukPos2[W].X*(100-StukDelta))+(StukPos1[W].X*StukDelta)) / 100,
                    Y-Obj^.Max.Y div 2+((StukPos2[W].Y*(100-StukDelta))+(StukPos1[W].Y*StukDelta)) / 100,
                    Z-Obj^.Max.Z div 2+((StukPos2[W].Z*(100-StukDelta))+(StukPos1[W].Z*StukDelta)) / 100,
                    W,VlakSet)
        end;

        if Assigned(EditLink) then
        begin
          try
            if FHighLightDraw and EditLink.MouseOverRaster and EditLink.SetPosition(true,x+1,y+1,z+1,0) then
            begin
              AddBlock(0,
                      X-Obj^.Max.X div 2,
                      Y-Obj^.Max.Y div 2,
                      Z-Obj^.Max.Z div 2,HighLightDrawIndex,[1,2,3,4,5,6]);
            end
            else
            if FHighLightGrid and EditLink.MouseOverRaster and (EditLink.ZPos.Value=(Z+1)) then
            begin
(*            if boolean(W) and (W <= MaxStukjes) and InPuzzel[W] then
                VlakSet := []
              else*)
                VlakSet := [5,6];
              if (X=0           ) then VlakSet := VlakSet + [1];
              if (X=Obj^.Max.X-1) then VlakSet := VlakSet + [2];
              if (Y=0           ) then VlakSet := VlakSet + [3];
              if (Y=Obj^.Max.Y-1) then VlakSet := VlakSet + [4];

              AddBlock(0,
                      X-Obj^.Max.X div 2,
                      Y-Obj^.Max.Y div 2,
                      Z-Obj^.Max.Z div 2,HighLightGridIndex,VlakSet);
            end;
          except
            {I dont't care just continue :-)}
          end;
        end;
        inc(P);
      end;

  if assigned(fOnMouseOverPiece) and MouseOverView then
    CheckMouseOverPiece(true);

  if DoOpenGL then
  begin
(*
    SetMatDiffuse(1.0,1.0,1.0,1.0);
    glBindTexture(GL_TEXTURE_2D, Textures[0]);
    glBegin(GL_QUADS);
    SetMatDiffuse(0.8,0.8,0.8,0.4);
                 // Front Face
                  glNormal3f( 0.0, 0.0, -4000.0);					// Normal Pointing Towards Viewer
                  glTexCoord2f(0.0, 0.0); glVertex3f(-20000.0,  20000.0,  20000.0);	// Point 4 (Front)
                  glTexCoord2f(8.0, 0.0); glVertex3f( 20000.0,  20000.0,  20000.0);	// Point 3 (Front)
                  glTexCoord2f(8.0, 8.0); glVertex3f( 20000.0, -20000.0,  20000.0);	// Point 2 (Front)
                  glTexCoord2f(0.0, 8.0); glVertex3f(-20000.0, -20000.0,  20000.0);	// Point 1 (Front)

                  glNormal3f( 0.0, 0.0,4000.0);					// Normal Pointing Away From Viewer
                  glTexCoord2f(8.0, 0.0); glVertex3f( 20000.0, -20000.0, -20000.0);	// Point 4 (Back)
                  glTexCoord2f(8.0, 8.0); glVertex3f( 20000.0,  20000.0, -20000.0);	// Point 3 (Back)
                  glTexCoord2f(0.0, 8.0); glVertex3f(-20000.0,  20000.0, -20000.0);	// Point 2 (Back)
                  glTexCoord2f(0.0, 0.0); glVertex3f(-20000.0, -20000.0, -20000.0);	// Point 1 (Back)

  //  glBindTexture(GL_TEXTURE_2D, Textures[2]);
    SetMatDiffuse(0.9,0.7,0.2,0.3);
                  // Right face
                  glNormal3f(-88.0, 0.0, 0.0);					// Normal Pointing Right
                  glTexCoord2f(8.0, 8.0); glVertex3f( 20000.0, -20000.0,  20000.0);	// Point 4 (Right)
                  glTexCoord2f(8.0, 0.0); glVertex3f( 20000.0,  20000.0,  20000.0);	// Point 3 (Right)
                  glTexCoord2f(0.0, 0.0); glVertex3f( 20000.0,  20000.0, -20000.0);	// Point 2 (Right)
                  glTexCoord2f(0.0, 8.0); glVertex3f( 20000.0, -20000.0, -20000.0);	// Point 1 (Right)
                  // Left Face
                  glNormal3f( 88.0, 0.0, 0.0);					// Normal Pointing Left
                  glTexCoord2f(0.0, 8.0); glVertex3f(-20000.0,  20000.0, -20000.0);	// Point 4 (Left)
                  glTexCoord2f(0.0, 0.0); glVertex3f(-20000.0,  20000.0,  20000.0);	// Point 3 (Left)
                  glTexCoord2f(8.0, 0.0); glVertex3f(-20000.0, -20000.0,  20000.0);	// Point 2 (Left)
                  glTexCoord2f(8.0, 8.0); glVertex3f(-20000.0, -20000.0, -20000.0);	// Point 1 (Left)
    glEnd;
    glBindTexture(GL_TEXTURE_2D, Textures[1]);
    glBegin(GL_QUADS);
    SetMatDiffuse(1.0,1.0,1.0,0.3);
                  // Top Face
                  glNormal3f( 0.0, -830.0, 0.0);					// Normal Pointing Up
                  glTexCoord2f(0.0, 0.0); glVertex3f( 20000.0,  20000.0, -20000.0);	// Point 4 (Top)
                  glTexCoord2f(8.0, 0.0); glVertex3f( 20000.0,  20000.0,  20000.0);	// Point 3 (Top)
                  glTexCoord2f(8.0, 8.0); glVertex3f(-20000.0,  20000.0,  20000.0);	// Point 2 (Top)
                  glTexCoord2f(0.0, 8.0); glVertex3f(-20000.0,  20000.0, -20000.0);	// Point 1 (Top)
                  // Bottom Face
    glEnd;
    glBindTexture(GL_TEXTURE_2D, Textures[2]);
    glBegin(GL_QUADS);
                  glNormal3f( 0.0,88.0, 0.0);					// Normal Pointing Down
                  glTexCoord2f(0.0, 0.0); glVertex3f(-20000.0, -20000.0,  20000.0);	// Point 4 (Bottom)
                  glTexCoord2f(8.0, 0.0); glVertex3f( 20000.0, -20000.0,  20000.0);	// Point 3 (Bottom)
                  glTexCoord2f(8.0, 8.0); glVertex3f( 20000.0, -20000.0, -20000.0);	// Point 2 (Bottom)
                  glTexCoord2f(0.0, 8.0); glVertex3f(-20000.0, -20000.0, -20000.0);	// Point 1 (Bottom)
    glEnd;
*)
    SwapBuffers(WinDC); // copy back buffer to front
    DeactivateRenderingContext; // release control of context
    inc(FramesPerSecond);
  end
  else
  begin
    if LineDrawing.Value then
      SelectObject(DrawDC,WhiteBrush)
    else
      SelectObject(DrawDC,BlackBrush);
    SelectObject(DrawDC,NullPen);
    Rectangle(DrawDC,0,0,Width+1,Height+1);

    Vlakken.ResetGet;
    while Vlakken.Get(VlakRecPtr) do
      With VlakRecord(VlakRecPtr^) do
        TekenVlak(Vlak,Kleur,Face,DrawLine);

    inc(FramesPerSecond);

(*
  with Bitmap.Canvas do
  begin
    Font.Color := clWhite;
    Font.Size := 16;
    Brush.Color := clBlack;
    TextOut(4,0,IntToStr(LastFramesPerSecond)+' , '+IntToStr(VlakCount));
  end;
*)

{$IFDEF SHOWVECTORS}
    begin
      XOff := 0;
      YOff := 0;
      for tel := 1 to 3 do
        with MoveAngles[Tel] do
        begin
          XOff := Trunc(sqrt(X*X+Y*Y));
          if abs(XOff)>YOff then
            YOff := XOff;
        end;
      XOff := YOff;
      YOff := Height - YOff;
      inc(XOff,5);
      dec(YOff,5);

  (*
      if DoOpenGL then
      begin
      end
      else
  *)
      for tel := 1 to 3 do
        with MoveAngles[Tel] do
        begin
          SelectObject(DrawDC,Pens[Tel,1]);
          windows.MoveToEx(DrawDC,XOff,YOff,nil);
          TX := XOff+X;
          TY := YOff+Y;
          windows.LineTo(  DrawDC,TX,    TY    );
          with MoveAngles[Tel mod 3+1] do
            windows.LineTo(DrawDC,TX+(XOff+X-TX) div 5,TY+(YOff+Y-TY) div 5);
          windows.MoveToEx(DrawDC,TX,TY,nil);
          with MoveAngles[Tel mod 3+1] do
            windows.LineTo(DrawDC,TX+(XOff-X-TX) div 5,TY+(YOff-Y-TY) div 5);
(*
          windows.MoveToEx(DrawDC,TX,TY,nil);
          with MoveAngles[(Tel+1) mod 3+1] do
            windows.LineTo(DrawDC,TX+(XOff+X-TX) div 10,TY+(YOff+Y-TY) div 10);
          windows.MoveToEx(DrawDC,TX,TY,nil);
          with MoveAngles[(Tel+1) mod 3+1] do
            windows.LineTo(DrawDC,TX+(XOff-X-TX) div 10,TY+(YOff-Y-TY) div 10);
*)
          windows.MoveToEx(DrawDC,XOff,YOff,nil);
          windows.LineTo(  DrawDC,XOff-X,YOff-Y);
        end;
      if RightMouseDown then
      begin
        SelectObject(DrawDC,Pens[4,1]);
        windows.MoveToEx(DrawDC,XOff,YOff,nil);
        windows.LineTo(  DrawDC,XOff+Line1.X,YOff+Line1.Y);
        SelectObject(DrawDC,Pens[5,1]);
        windows.MoveToEx(DrawDC,XOff,YOff,nil);
        windows.LineTo(  DrawDC,XOff+Line2.X,YOff+Line2.Y);
      end;
    end;  
{$ENDIF}

    if not ShowMode then
      BitBlt(WinDC,BorderWidth,BorderWidth,Width,Height,DrawDC,0,0,cmSrcCopy);

  end;

  InTekenPuzzel := false;

  {Auto zoom van/tot maximum}

  if AutoZoom.Value then
  begin
    if Max3DDist<>0 then
    begin

      Max3DDist := Round((160 / Sqrt(Sqrt(Max3DDist)))+800 / Sqrt(Max3DDist));
      if BlokSize.Value <> Max3DDist then
      begin
        if (Max3DDist<>LastMax3DDist) or ((LastZoomIn=(BlokSize.Value < Max3DDist)) and not ZoomFinished) then
        begin
          ZoomFinished := false;
          LastMax3DDist := Max3DDist;
          LastZoomIn    := BlokSize.Value < Max3DDist;

          if BlokSize.Value < Max3DDist then
            BlokSize.Value := BlokSize.Value+((Max3DDist-BlokSize.Value) div 20)+(BlokSize.Value div 30)
          else
            BlokSize.Value := BlokSize.Value+((Max3DDist-BlokSize.Value) div 20)-(BlokSize.Value div 30);;
        end
        else
          ZoomFinished := true;
      end;
    end;
(*
    else
    begin
      if (MaxX<>0) and (MaxY<>0) then
      begin
        {Alle waarden omreken tot getallen die uitdrukken hoveel het venster te
         groot of te klein is. - is te klein}
        dec(MaxX,XCenter*SpeedFactor div 5);
    {    inc(MinX,XCenter);}
        dec(MaxY,YCenter*SpeedFactor div 5);
    {    inc(MinY,YCenter);}
        MaxX := MaxX*-1;
        MaxY := MaxY*-1;

        if ((MaxX<0) or (MaxY<0) or (MinX<0) or (MinY<0)) and
           (BlokSize.Value>BlokSizeMin                  ) then
        begin
          if MaxY<MaxX then
            MaxX := MaxY;
          if MinX<MaxX then
            MaxX := MinX;
          if MinY<MaxX then
            MaxX := MinY;

          BlokSize.Value := BlokSize.Value+(MaxX div 30)-1;
          DoRedraw := 1;
        end
        else
        if (MaxX>10) and (MaxY>10) and (MinX>10) and (MinY>10) and
           (BlokSize.Value<BlokSizeMax                       ) then
        begin
          if MaxY<MaxX then
            MaxX := MaxY;
          if MinX<MaxX then
            MaxX := MinX;
          if MinY<MaxX then
            MaxX := MinY;

          BlokSize.Value := BlokSize.Value+(MaxX div 30)+1;
          DoRedraw := 1;
        end;
      end;
    end;
*)
  end;
end;

procedure T3DPuzzelDraw.UpdateMemBM;
begin
  {Memory bitmap aanpassen of resizen}
  if (LastWidth  <> Width ) or
     (LastHeight <> Height) then
  if assigned(OurControl) then
  begin
    LastWidth  := Width;
    LastHeight := Height;
    WinDC   := TStomComponentOmGetDeviceContextUitTeVoeren(OurControl).GetDevContext;
    if DoOpenGL then
    begin
      wglMakeCurrent(WinDC,RC); // another way to make context drawable
      glViewport(0,0,LastWidth,LastHeight); // specify a viewport (has not necessarily to be the entire window)
      glMatrixMode(GL_PROJECTION); // activate projection matrix
      glLoadIdentity;              // set initial state
      gluPerspective(35,Width/Height,-1000,1000); // specify perspective params (see OpenGL.hlp)
      glMatrixMode(GL_MODELVIEW); // activate projection matrix
      glLoadIdentity;              // set initial state
//      TexturesCreated := false;
      wglMakeCurrent(0,0); // another way to release control of context
    end
    else
    begin
      if MemBM<>0 then
      begin
        SelectObject(DrawDC,OldBM);
        DeleteObject(MemBM);
        MemBM := 0;
      end;
      MemBM   := CreateCompatibleBitmap(WinDC,Width,Height);
      OldBM   := SelectObject(DrawDC,MemBM);
      if LineDrawing.Value then
        SelectObject(DrawDC,WhiteBrush)
      else
        SelectObject(DrawDC,BlackBrush);
      SelectObject(DrawDC,NullPen);
      Rectangle(DrawDC,0,0,Width+1,Height+1);
    end;
  end;
end;

procedure T3DPuzzelDraw.UpdateOurControl;
begin
  if OurControl is TPanel then
    BorderWidth := TPanel(OurControl).BevelWidth
  else
    BorderWidth := 0;
  TStomComponentOmGetDeviceContextUitTeVoeren(OurControl).OnResize := FormResize;
  WinDC   := TStomComponentOmGetDeviceContextUitTeVoeren(OurControl).GetDevContext;
  FormResize(Self);
end;

procedure T3DPuzzelDraw.UpdateForNextFrame;
begin
  if DoOpenGL <> DoOpenGLLinkVar.Value then
  begin
//    DeleteDC(DrawDC);
    SelectObject(DrawDC,OldBM);
    DeleteDC(MemDC);
    DeleteObject(MemBM);

    DoOpenGL := DoOpenGLLinkVar.Value;
    if DoOpenGL then
    begin
      TexturesCreated := false;
      WinDC := TStomComponentOmGetDeviceContextUitTeVoeren(OurControl).GetDevContext;
      RC := CreateRenderingContext(WinDC,[opDoubleBuffered],16,16);
      UpdateOurControl;
  //    LoadOpenGLTextures;
    end
    else
    begin
      // Textures opruimen
      if TexturesCreated then
        DeleteOpenGLTextures;
      DestroyRenderingContext(RC);
      MemDC := CreateCompatibleDC(WinDC);
      MemBM := CreateCompatibleBitmap(WinDC,Width,Height);
    end;
    LastWidth  := 0;
    LastHeight := 0;
  end;

  if assigned(NewControl) then
  begin
    TStomComponentOmGetDeviceContextUitTeVoeren(OurControl).OnResize := nil;
    OurCOntrol := NewControl;
    NewControl := nil;

    UpdateOurControl;
  end;

  FHighLightDraw := HighLightDraw.Value;
  FHighLightGrid := HighLightGrid.Value;

  if DrawEdge.Value then
  begin
    if DoDrawEdge < 10 then
    begin
      Inc(DoDrawEdge,1);
      DoRedraw := 1;
    end;
  end
  else
    if DoDrawEdge >0 then
    begin
      dec(DoDrawEdge,1);
      DoRedraw := 1;
    end;

  if PuzOpenEdge.Value then
  begin
    if OpenEdge <> (BlokSize.Value div 5) then
    begin
      if OpenEdge > (BlokSize.Value div 5) then
        OpenEdge := (BlokSize.Value div 5)
      else
        Inc(OpenEdge,((BlokSize.Value div 5)-OpenEdge)*SpeedFactor div 200+1);
      DoRedraw := 1;
    end;
  end
  else
    if OpenEdge >0 then
    begin
      dec(OpenEdge,OpenEdge div 20+1);
      DoRedraw := 1;
    end;

  if not DoOpenGL then
  begin
  {  ShowMode := DoShowMode;}
  {  DoShowMode := false;}
  {  if ShowMode then
      DrawDC := WinDC
    else}
      DrawDC := MemDC;
  end;

  if AutoRotateX.Value then RotateX.Value := (3600+RotateX.Value+RotateSpeedX.Value*SpeedFactor div 10) mod 3600;
  if AutoRotateY.Value then RotateY.Value := (3600+RotateY.Value+RotateSpeedY.Value*SpeedFactor div 10) mod 3600;
  if AutoRotateZ.Value then RotateZ.Value := (3600+RotateZ.Value+RotateSpeedZ.Value*SpeedFactor div 10) mod 3600;

  NewRotationMatrix := SwapMatrix(NewRotationMatrix);
  Rotate3DMatrix(NewRotationMatrix,Zas,(3600+BlokRotate.Z-RotateZ.Value) mod 3600);
  Rotate3DMatrix(NewRotationMatrix,Yas,(3600+BlokRotate.Y-RotateY.Value) mod 3600);
  Rotate3DMatrix(NewRotationMatrix,Xas,(3600+BlokRotate.X-RotateX.Value) mod 3600);
  NewRotationMatrix := SwapMatrix(NewRotationMatrix);

  BlokRotate.X := RotateX.Value;
  BlokRotate.Y := RotateY.Value;
  BlokRotate.Z := RotateZ.Value;

  RotationMatrix := NewRotationMatrix;

//  Init3DMatrix(RotationMatrix);
//  Rotate3DMatrix(RotationMatrix,Zas,(3600+BlokRotate.Z) mod 3600);
//  Rotate3DMatrix(RotationMatrix,Yas,(3600+BlokRotate.Y) mod 3600);
//  Rotate3DMatrix(RotationMatrix,Xas,(3600+BlokRotate.X) mod 3600);

  StukPos1   := NewStukPos1;
  StukPos2   := NewStukPos2;

  if SetStukDelta then
  begin
    StukDelta := 100;
    SetStukDelta := false;
  end;

  if StukDelta>0 then
  begin
    if StukDeltaSlowOut then
      dec(StukDelta,(100-StukDelta)*SpeedFactor div 80+1)
    else
      dec(StukDelta,StukDelta*SpeedFactor div 80+1);
    DoRedraw := 1;
  end
  else
  begin
    StukDeltaSlowOut := false;
    StukDelta := 0;
  end;

  if EditLink<>Nil then
  begin
    NextObj := EditLink.ObjData;
  end;

  if (NextObj=PrevObj) and (NextObj<>Nil) then
  begin
    {Kopieer de data anders zitten thread en andere shit tegelijk in dezelfde var}
    try
      move(NextObj^,Obj^,SizeOf(TObject3DRecord));
      Obj^.Data := OurObjData;
      if assigned(NextObj^.Data) then
        move(NextObj^.Data^,Obj^.Data^,GetDataSize(Obj^.Max));
    except
      Obj^.Data := OurObjData;
      fillchar(Obj^.Data^,GetDataSize(Obj^.Max),0);
    end;

    if XCenter>(Width div 2) then
    begin
      dec(XCenter,(XCenter-(Width div 2))*SpeedFactor div 50+1);
      DoRedraw := 1;
    end
    else
      if XCenter<(Width div 2) then
      begin
        inc(XCenter,((Width div 2)-XCenter)*SpeedFactor div 50+1);
        DoRedraw := 1;
      end;
  end
  else
    if AnimatedChanges.Value and (XCenter>-(Width div 2)) then
    begin
      dec(XCenter,Width*SpeedFactor div 50);
      DoRedraw := 1;
    end
    else
    begin
      PrevObj := NextObj;
      if (NextObj<>Nil) then
      begin
        if AnimatedChanges.Value then
          XCenter := Width+Width div 2;
        DoRedraw := 1;
      end;
    end;

  if (NextObj=Nil) and (Obj<>nil) then
    fillchar(Obj^.Data^,GetDataSize(Obj^.Max),0);

  UpdateMemBM;
end;

procedure T3DPuzzelDraw.FormResize(Sender: TObject);
begin
  Height   := OurControl.ClientHeight-(BorderWidth*2);
  Width    := OurControl.ClientWidth-(BorderWidth*2);
  XCenter  := Width div 2;
  YCenter  := Height div 2;
  DoRedraw := 1;
end;

procedure T3DPuzzelDraw.DoUpdate;
begin
  DoRedraw := 5;
end;

procedure T3DPuzzelDraw.EditUpdate(Sender: TObject);
begin
  DoRedraw := 5;
end;

procedure T3DPuzzelDraw.SetControl(pControl : TControl);
begin
  NewControl := pControl;
end;

procedure T3DPuzzelDraw.ResetPositions;
begin
  fillchar(St,sizeOf(ST),true);
  fillchar(NewStukPos1,SizeOf(AlleStukjesPositiesType),0);
  fillchar(NewStukPos2,SizeOf(AlleStukjesPositiesType),0);
  StukDelta     := 0;
  SetStukDelta  := false;
  DoRedraw := 1;
end;

procedure T3DPuzzelDraw.SetNewPos(var SP1,SP2 : AlleStukjesPositiesType);
begin
  NewStukPos1 := SP1;
  NewStukPos2 := SP2;
end;


procedure T3DPuzzelDraw.LoadOpenGLTextures;
var
  Tel1,Tel2,Tel3 : integer;
  W              : integer;
  BM             : Tbitmap;
  Data           : packed array[0..128*128] of packed record R,G,B : byte end;
begin
//  exit;

//  ActivateRenderingContext(WinDC,RC); // make context drawable
  // Create MipMapped Texture
  glGenTextures(TextureList.Count, @textures);					// Create a texture
  for tel3 := 0 to TextureList.Count-1 do
  begin
    BM := TBitmap.Create;
    BM.Canvas.Lock;
    TextureList.GetBitmap(Tel3,BM);

    for tel1 := 0 to 127 do
      for tel2 := 0 to 127 do
      begin
        with data[Tel2*128+Tel1] do
        begin
          W := BM.Canvas.Pixels[Tel2,Tel1];
          R := RGBA(W).R;
          G := RGBA(W).G;
          B := RGBA(W).B;
        end;
      end;

    BM.Canvas.UnLock;
    FreeAndNil(BM);

    glBindTexture(GL_TEXTURE_2D, textures[Tel3]);
    glTexParameteri(GL_TEXTURE_2D,GL_TEXTURE_MAG_FILTER,GL_LINEAR);
    glTexParameteri(GL_TEXTURE_2D,GL_TEXTURE_MIN_FILTER,GL_LINEAR_MIPMAP_NEAREST);
    gluBuild2DMipmaps(GL_TEXTURE_2D, 3, 128, 128, GL_RGB, GL_UNSIGNED_BYTE, @Data);
  end;
//  glBindTexture(GL_TEXTURE_2D, textures[11]);
//  DeactivateRenderingContext; // release control of context
end;

procedure T3DPuzzelDraw.DeleteOpenGLTextures;
begin
  glDeleteTextures(TextureList.Count, @textures);					// Create a texture
  TexturesCreated := false;
end;

procedure T3DPuzzelDraw.SwitchOpenGL;
begin
  DoUpdate;
end;

constructor T3DPuzzelDraw.Create(pControl : TControl);
begin
  Init3DMatrix(NewRotationMatrix);

  inherited create(false);

  SpeedFactor   := 10;

  BlokSize      := TIntegerLinkVar.Create;

  HighLightDraw := TBooleanLinkVar.Create;
  DoOpenGLLinkVar := TBooleanLinkVar.Create;
  HighLightGrid := TBooleanLinkVar.Create;
  DrawEdge      := TBooleanLinkVar.Create;
  PuzOpenEdge   := TBooleanLinkVar.Create;
  LineDrawing   := TBooleanLinkVar.Create;

  RotateX       := TIntegerLinkVar.Create;
  RotateY       := TIntegerLinkVar.Create;
  RotateZ       := TIntegerLinkVar.Create;

  RotateSpeedX  := TIntegerLinkVar.Create;
  RotateSpeedY  := TIntegerLinkVar.Create;
  RotateSpeedZ  := TIntegerLinkVar.Create;

  AutoRotateX   := TBooleanLinkVar.Create;
  AutoRotateY   := TBooleanLinkVar.Create;
  AutoRotateZ   := TBooleanLinkVar.Create;

  AutoZoom      := TBooleanLinkVar.Create;

  AnimatedChanges := TBooleanLinkVar.Create;

  BlokSize.Value := 110;

  HighLightDraw.Value := True;
  HighLightGrid.Value := True;
  DrawEdge.Value      := True;

  RotateX.Value := 150;
  RotateY.Value := 150;

  RotateSpeedX.Value := 7;
  RotateSpeedY.Value := 9;
  RotateSpeedZ.Value := 2;

  AutoZoom.Value := true;
  AnimatedChanges.Value := true;

  BlokSize.AddVarLink(TProcedureLink.Create(DoUpdate));

  AutoRotateX.AddVarLink(TProcedureLink.Create(DoUpdate));
  AutoRotateY.AddVarLink(TProcedureLink.Create(DoUpdate));
  AutoRotateZ.AddVarLink(TProcedureLink.Create(DoUpdate));
  AutoZoom.AddVarLink(TProcedureLink.Create(DoUpdate));

  RotateX.AddVarLink(TProcedureLink.Create(DoUpdate));
  RotateY.AddVarLink(TProcedureLink.Create(DoUpdate));
  RotateZ.AddVarLink(TProcedureLink.Create(DoUpdate));

  RotateSpeedX.AddVarLink(TProcedureLink.Create(DoUpdate));
  RotateSpeedY.AddVarLink(TProcedureLink.Create(DoUpdate));
  RotateSpeedZ.AddVarLink(TProcedureLink.Create(DoUpdate));

  DoOpenGLLinkVar.AddVarLink(TProcedureLink.Create(SwitchOpenGL));
  HighLightDraw.AddVarLink(TProcedureLink.Create(DoUpdate));
  HighLightGrid.AddVarLink(TProcedureLink.Create(DoUpdate));
  DrawEdge.AddVarLink(TProcedureLink.Create(DoUpdate));
  PuzOpenEdge.AddVarLink(TProcedureLink.Create(DoUpdate));
  LineDrawing.AddVarLink(TProcedureLink.Create(DoUpdate));

  OurControl := pControl;

  UpdateOurControl;
  MemDC := CreateCompatibleDC(WinDC);
  MemBM := CreateCompatibleBitmap(WinDC,Width,Height);
  UpdateMemBM;
//  DoOpenGLLinkVar.Value := true;

  ResetPositions;

  OurObj.Max.X := PuzzelMaxX;
  OurObj.Max.Y := PuzzelMaxY;
  OurObj.Max.Z := PuzzelMaxZ;
  GetMem(OurObjData,GetDataSize(OurObj.Max));

  Obj := @OurObj;
  Obj^.Data := OurObjData;
  fillchar(Obj^.Data^,GetDataSize(Obj^.Max),0);
end;

procedure T3DPuzzelDraw.Execute;
var
  TimeBefore: integer;

  function ControlVisible(Control : TControl) : boolean;
  begin
    Result := true;
    while Result and Assigned(Control) do
    begin
      Result  := Control.Visible;
      Control := Control.Parent;
    end;
  end;

begin
  while not Application.Terminated do
  begin
    try
      if ControlVisible(OurControl) and (DoRedraw>0) then
      begin
        TimeBefore := GetTickCount;
        TekenPuzzelOpnieuw;
        dec(TimeBefore,GetTickCount);
        if TimeBefore<-30 then
        begin
          SpeedFactor := (TimeBefore-20) div -3;
          if SpeedFactor>=50 then
            SpeedFactor := 49;
          sleep(5);
        end
        else
        begin
          SpeedFactor := 10;
          sleep(30+TimeBefore);
        end;
      end
      else
        Sleep(100);
    except
    end;

    {ff stoppen als dat moet}
    if HoldAnitmation then
    begin
      AnimationOnHold := true;
      while HoldAnitmation do
        SLeep(10);
      AnimationOnHold := false;
    end;
  end;
end;

destructor T3DPuzzelDraw.Destroy;
begin
  inherited;

  DoOpenGL := false;
  UpdateForNextFrame;

  if assigned(Vlakken) then
    dispose(Vlakken,Done);

  DeleteDC(DrawDC);
  DeleteDC(MemDC);
  DeleteObject(MemBM);

  {LinkVars opruimen}
  AnimatedChanges.Destroy;
  BlokSize.Destroy;
  HighLightDraw.Destroy;
  DoOpenGLLinkVar.Destroy;
  HighLightGrid.Destroy;
  DrawEdge.Destroy;
  PuzOpenEdge.Destroy;
  LineDrawing.Destroy;
  RotateX.Destroy;
  RotateY.Destroy;
  RotateZ.Destroy;
  RotateSpeedX.Destroy;
  RotateSpeedY.Destroy;
  RotateSpeedZ.Destroy;
  AutoRotateX.Destroy;
  AutoRotateY.Destroy;
  AutoRotateZ.Destroy;
  AutoZoom.Destroy;
end;

{ TStomComponentOmGetDeviceContextUitTeVoeren }

function TStomComponentOmGetDeviceContextUitTeVoeren.GetDevContext: HDC;
var
  WinHandle : Hwnd;
begin
  Result := GetDeviceContext(WinHandle);
end;

procedure T3DPuzzelDraw.SetEditLink(const Value: TEditRaster);
begin
  FEditLink := Value;
  FEditLink.OnUpdate := EditUpdate;
end;

procedure T3DPuzzelDraw.SuspendAnimation;
begin
  HoldAnitmation := true;
  while not AnimationOnHold do
    Sleep(5);
end;

procedure T3DPuzzelDraw.ResumeAnimation;
begin
  HoldAnitmation := false;
  DoRedraw := 5;
end;

procedure T3DPuzzelDraw.SetTheNextObj(pNextObj: PObject3DRecord);
begin
  {Voorkom dat dit tijdens de move gebeurt}
  SuspendAnimation;

  ResetPositions;
  NextObj := pNextObj;
(*
  NextObj := @OurNextObj;
  move(pNextObj^,NextObj^,SizeOf(TObject3DRecord));
  NextObj^.Data := OurNextObjData;
  move(pNextObj^.Data^,NextObj^.Data^,GetDataSize(Obj^.Max));
*)
  ResumeAnimation;
end;

procedure UpdateBrushesEnPens;
var
  Tel,Face : integer;
  Color : longint;
begin
{  SelectObject(DrawDC,BlackBrush);
  SelectObject(DrawDC,BlackPen);}
  for tel := 1 to MaxStukjes do
    if ColorTable[Tel] <> LastColorTable[Tel] then
    begin
      LastColorTable[Tel] := ColorTable[Tel];
      for Face := 1 to 3 do
      begin
        if Brushes[Tel,Face]<>0 then
          DeleteObject(Brushes[Tel,Face]);

        Color := ChangeColor(ColorTable[Tel] and $FFFFFF,Face-1);

        Brushes[Tel,Face] := CreateSolidBrush(Color);
        if Face <= 1 then
        begin
          if Pens[Tel,Face]<>0 then
            DeleteObject(Pens[Tel,Face]);
          Pens[Tel,Face] := CreatePen(PS_Solid,2{3-Face},Color);
        end;
      end;
    end;
end;
(*
function GetPieceNrFromColor(Color : longint) : integer;
type
  C = packed Record
    R,G,B,W : byte;
  end;
var
  Tel      : integer;

  Intens1  : integer;
  Color2   : integer;

  Factor       : real;

  SmallestDiff : real;
  Diff         : real;

begin
  Result := 0;
  if Color=0 then
    exit;
  SmallestDiff := 100000;
  Intens1 := (C(Color).R+C(Color).G+C(Color).B);
  for tel := 1 to MaxStukjes do
  begin
    Color2 := ColorTable[Tel];
    Factor := Intens1/(C(Color2).R+C(Color2).G+C(Color2).B);
    Diff   := abs(C(Color2).R*Factor-C(Color).R)+
              abs(C(Color2).G*Factor-C(Color).G)+
              abs(C(Color2).B*Factor-C(Color).B);
    if Diff<SmallestDiff then
    begin
      SmallestDiff := Diff;
      Result := Tel;
    end;
  end;
end;
*)
procedure T3DPuzzelDraw.SetOnMouseOverPiece(const Value: TMouseOverPiece);
begin
  FOnMouseOverPiece := Value;
end;

var
  NullBrush : TLogBrush;

procedure UnitInitialization;
begin
  fillchar(LastColorTable,SizeOf(LastColorTable),0);
  fillchar(Brushes       ,SizeOf(Brushes       ),0);
  fillchar(Pens          ,SizeOf(Pens          ),0);

  NullBrush.lbStyle := BS_Null;
  NullBrush.lbColor := 0;
  NullBrush.lbHatch := 0;
  TransparantBrush     := CreateBrushIndirect(NullBrush);
  WhiteBrush           := CreateSolidBrush($FFFFFF);
  BlackBrush           := CreateSolidBrush($000000);
  BlackPen             := CreatePen(PS_Solid,1,$60606060);
  SellectedPen         := CreatePen(PS_INSIDEFRAME,1,$FFFFFF);
  NullPen              := CreatePen(PS_Null ,0,0);
  HighLightGridPen     := CreatePen(PS_Solid,1,$C0C0C0);
  HighLightGridBackPen := CreatePen(PS_Solid,1,$707070);
  HighLightDrawBrush   := CreateHatchBrush(HS_DiagCross,$E050D0);
  HighLightDrawPen     := CreatePen(PS_Solid,1,$C0C0C0);

  UpdateBrushesEnPens;
end;

procedure UnitFinalization;
var
  Tel,Face  : integer;
begin
  {Brushes opruimen}
  for tel := 1 to MaxStukjes do
    for Face := 1 to 6 do
    begin
      if Brushes[Tel,Face]<>0 then
        DeleteObject(Brushes[Tel,Face]);
      if Face <= 2 then
        if Pens[Tel,Face]<>0 then
          DeleteObject(Pens[Tel,Face]);
    end;

  DeleteObject(BlackBrush);
  DeleteObject(WhiteBrush);
  DeleteObject(BlackPen);
  DeleteObject(SellectedPen);
  DeleteObject(NullPen);
  DeleteObject(TransparantBrush);
  DeleteObject(HighLightGridPen);
  DeleteObject(HighLightGridBackPen);
  DeleteObject(HighLightDrawBrush);
  DeleteObject(HighLightDrawPen);
end;

initialization
  UnitInitialization;

finalization
  UnitFinalization;

{$WARNINGS OFF}
end.




PuzzelObj+Offsets => Puzz3DDrawEngine => Screen

PuzzelObj+Offsets => Puzz3DDrawEngine => 3DDrawEnginem => Screen

Old
  SetObj
  SetOfs

  DrawFrame
    AddAllBlocks at the appropiate offset and render

  Done

New
  SetObj
    AddAllBlocks in faces per object and give the object to the lower 3D engine
  SetOfs
    Change the positions of the objects in the 3D engine

  DrawFrame
    Give all other info to the engine
    Give the 3DEngine the draw command


Engine needs to have the following
  -Multiple objects at different offsets/rotations
  -OpenGl or not
  -Highlighted object
  -Object textures for opengl
  -Object color
  -Object lines
  -Object transparant

Goal
  Free rotating pieces
  Genrate overview off all pieces in a puzzle
