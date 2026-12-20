unit Puzz3DViewFrame;

interface

uses
  SysUtils, WinTypes, WinProcs, Messages, Classes, Graphics, Controls,
  Forms, Dialogs, PuzzDef, Menus,
  Puzz3dThread, AKColors, AKVarLink, AKGraphics, AKEditRaster,
  StdCtrls, ExtCtrls, Buttons, ImgList, ComCtrls,
  Unt3D;
type
  TMouseOverPieceProc   = procedure(PieceNr : integer) of object;
  TMouseCoordinatesProc = procedure(X,Y : integer) of object;
  TPuzzel3DViewFrame = class(TFrame)
    ControlPanel3D: TPanel;
    ZoomPanel: TPanel;
    ShowPanel: TPanel;
    RotateGroupBox: TGroupBox;
    AutoRotateZ: TSpeedButton;
    AutoRotateY: TSpeedButton;
    AutoRotateX: TSpeedButton;
    RotateSpeedX: TTrackBar;
    RotateSpeedY: TTrackBar;
    RotateSpeedZ: TTrackBar;
    RotateZ: TScrollBar;
    RotateY: TScrollBar;
    RotateX: TScrollBar;
    EditPosition: TSpeedButton;
    EditLayer: TSpeedButton;
    OpenEdges: TSpeedButton;
    Edges: TSpeedButton;
    Label1: TLabel;
    Label2: TLabel;
    Label3: TLabel;
    Zoom: TScrollBar;
    AutoZoom: TSpeedButton;
    ImageList1: TImageList;
    OpenGLButton: TSpeedButton;
    TextureButton: TSpeedButton;
    PopupMenu1: TPopupMenu;
    miLight: TMenuItem;
    miTexture: TMenuItem;
    None1: TMenuItem;
    Wood11: TMenuItem;
    miColor: TMenuItem;
    Wood21: TMenuItem;
    Wood31: TMenuItem;
    Panel1: TPanel;
    Panel2: TPanel;
    Panel3: TPanel;
    ScrollBar1: TScrollBar;

    constructor Create(AOwner: TComponent); override;
    destructor  Destroy; override;

    procedure FormPaint(var Message: TWMPaint); message WM_PAINT;
    procedure FormMouseDown(Sender: TObject; Button: TMouseButton;
      Shift: TShiftState; X, Y: integer);
    procedure FormMouseUp(Sender: TObject; Button: TMouseButton;
      Shift: TShiftState; X, Y: integer);
    procedure FormMouseMove(Sender: TObject; Shift: TShiftState; X,
      Y: integer);
    procedure ZoomChange(Sender: TObject);
    procedure AutoRotateXClick(Sender: TObject);
    procedure AutoRotateYClick(Sender: TObject);
    procedure AutoRotateZClick(Sender: TObject);
    procedure TextureButtonClick(Sender: TObject);
    procedure OpenGLButtonClick(Sender: TObject);
    procedure Panel2MouseDown(Sender: TObject; Button: TMouseButton;
      Shift: TShiftState; X, Y: Integer);
    procedure Panel1Click(Sender: TObject);
    procedure Panel3MouseDown(Sender: TObject; Button: TMouseButton;
      Shift: TShiftState; X, Y: Integer);
    procedure RotateXScroll(Sender: TObject; ScrollCode: TScrollCode;
      var ScrollPos: Integer);
    procedure RotateYScroll(Sender: TObject; ScrollCode: TScrollCode;
      var ScrollPos: Integer);
    procedure RotateZScroll(Sender: TObject; ScrollCode: TScrollCode;
      var ScrollPos: Integer);
    procedure ScrollBar1Change(Sender: TObject);
  private
    { Private declarations }

    MouseDown : boolean;
    LastRotateX : integer;
    LastRotateY : integer;
    LastRotateZ : integer;
    LastX     : integer;
    LastY     : integer;
    OriginalPanel1Width  : integer;
    OriginalPanel1Height : integer;
    MousePieceNr         : integer;
    FOnMouseOverPiece: TMouseOverPieceProc;
    FOnRightMouseDrag: TMouseCoordinatesProc;
    FOnRightMouseUp: TMouseCoordinatesProc;
    FOnRightMouseDown: TMouseCoordinatesProc;

    SaveMatrix1 : T3DMatrix;
    SaveMatrix2 : T3DMatrix;

    procedure SetOnMouseOverPiece(const Value: TMouseOverPieceProc);
    procedure SetMousePieceNr(X, Y: integer);
    procedure DoMouseOverPiece(PieceNr: integer);

    procedure CMMouseLeave(var Message: TMessage); message CM_MOUSELEAVE;
    procedure SetOnRightMouseDown(const Value: TMouseCoordinatesProc);
    procedure SetOnRightMouseDraG(const Value: TMouseCoordinatesProc);
    procedure SetOnRightMouseUp(const Value: TMouseCoordinatesProc);

  public
    { Public declarations }
    Puzz3DDraw      : T3DPuzzelDraw;

    procedure SetPos(var SP1,SP2 : AlleStukjesPositiesType);
    procedure DoInit;

    property OnMouseOverPiece : TMouseOverPieceProc   read FOnMouseOverPiece write SetOnMouseOverPiece;
    property OnRightMouseUp   : TMouseCoordinatesProc read FOnRightMouseUp write SetOnRightMouseUp;
    property OnRightMouseDown : TMouseCoordinatesProc read FOnRightMouseDown write SetOnRightMouseDown;
    property OnRightMouseDrag : TMouseCoordinatesProc read FOnRightMouseDraG write SetOnRightMouseDraG;
  end;

implementation

{uses
  Main;}

{$R *.DFM}

function long2Str(L : longint) : string;
var
  S : string;
begin
  str(L,S);
  long2Str := S;
end;

procedure TPuzzel3DViewFrame.DoInit;
begin
  TextureList := ImageList1;
  Puzz3DDraw := T3DPuzzelDraw.Create(ShowPanel);
  with Puzz3DDraw do
  begin
    OnMouseOverPiece := DoMouseOverPiece;
    BlokSize.AddVarLink(TScrollBarLink.Create(Zoom,sbvPos));

    RotateX.AddVarLink(TScrollBarLink.Create(Self.RotateX,sbvPos));
    RotateY.AddVarLink(TScrollBarLink.Create(Self.RotateY,sbvPos));
    RotateZ.AddVarLink(TScrollBarLink.Create(Self.RotateZ,sbvPos));
    RotateX.Value := 1800;
    RotateY.Value := 1800;
    RotateZ.Value := 1800;
(*
    RotateX.AddVarLink(TEditTextLink.Create(Self.RotateEditX,ShowIntDiv10WidthDecimal));
    RotateY.AddVarLink(TEditTextLink.Create(Self.RotateEditY,ShowIntDiv10WidthDecimal));
    RotateZ.AddVarLink(TEditTextLink.Create(Self.RotateEditZ,ShowIntDiv10WidthDecimal));
*)
    RotateSpeedX.AddVarLink(TTrackBarLink.Create(Self.RotateSpeedX,tbvPos));
    RotateSpeedY.AddVarLink(TTrackBarLink.Create(Self.RotateSpeedY,tbvPos));
    RotateSpeedZ.AddVarLink(TTrackBarLink.Create(Self.RotateSpeedZ,tbvPos));

    AutoRotateX.AddVarLink(TSpeedButtonDownLink.Create(Self.AutoRotateX));
    AutoRotateY.AddVarLink(TSpeedButtonDownLink.Create(Self.AutoRotateY));
    AutoRotateZ.AddVarLink(TSpeedButtonDownLink.Create(Self.AutoRotateZ));

    AutoZoom.AddVarLink(TSpeedButtonDownLink.Create(Self.AutoZoom));

//    HighLightDraw.AddVarLink(TSpeedButtonDownLink.Create(Self.EditPosition));
    AnimatedChanges.AddVarLink(TSpeedButtonDownLink.Create(Self.EditPosition));
//    HighLightGrid.AddVarLink(TSpeedButtonDownLink.Create(Self.EditLayer));
    LineDrawing.AddVarLink(TSpeedButtonDownLink.Create(Self.EditLayer));
    DrawEdge.AddVarLink(TSpeedButtonDownLink.Create(Self.Edges));
    PuzOpenEdge.AddVarLink(TSpeedButtonDownLink.Create(Self.OpenEdges));
    DoOpenGLLinkVar.AddVarLink(TSpeedButtonDownLink.Create(Self.OpenGLButton));
//    AnimatedChanges.Value := false;
//    DoOpenGLLinkVar.AddVarLink(TControlEnabledLink.Create(Self.TextureButton));

{    DoShowMode := true;}
  end;
end;

procedure TPuzzel3DViewFrame.FormPaint(var Message: TWMPaint);
begin
  ControlPanel3D.SetBounds(ClientWidth-ControlPanel3D.Width,
                           ClientHeight-ControlPanel3D.Height,
                           ControlPanel3D.Width,
                           ControlPanel3D.Height);
  inherited;

  Puzz3DDraw.DoRedraw := 2;
end;

destructor TPuzzel3DViewFrame.Destroy;
begin
  if Assigned(Puzz3DDraw) then
    Puzz3DDraw.Destroy;

  inherited;
end;

procedure TPuzzel3DViewFrame.SetMousePieceNr(X,Y: integer);
{var
  AC : TAverageColor;
  dX,dY : integer;}
begin
  Puzz3DDraw.MouseOverView := true;
//  if not Puzz3DDraw.LockPieceAndAngle then
  begin
    Puzz3DDraw.CurrentMouseX := X-2;
    Puzz3DDraw.CurrentMouseY := Y-1;
  end;
  Puzz3DDraw.CheckMouseOverPiece;
(*
  AC := TAverageColor.Create;
  for dX := -2 to 1 do
    for dY := -2 to 1 do
      AC.AddRGB(GetPixel(Puzz3DDraw.WinDC,X+BorderWidth+dX,Y+BorderWidth+dY));

  MousePieceNr := GetPieceNrFromColor(AC.GetAverage);
{  ControlPanel3D.Color := AC.GetAverage;}

  FreeAndNil(AC);

  if MousePieceNr=0 then
    MousePieceNr := LastMousePieceNr
  else
  if LastMousePieceNr <> MousePieceNr then
  begin
    LastMousePieceNr := MousePieceNr;
    if assigned(FOnMouseOverPiece) then
      FOnMouseOverPiece(MousePieceNr);
  end;
*)
end;

procedure TPuzzel3DViewFrame.DoMouseOverPiece(PieceNr : integer);
begin
  if assigned(FOnMouseOverPiece) then
    FOnMouseOverPiece(PieceNr);
  MousePieceNr := PieceNr;
end;

procedure TPuzzel3DViewFrame.FormMouseDown(Sender: TObject; Button: TMouseButton;
  Shift: TShiftState; X, Y: integer);
begin
  if Button = mbLeft then
  begin
    MouseDown := true;
    LastRotateX := Puzz3DDraw.RotateX.Value;
    LastRotateY := Puzz3DDraw.RotateY.Value;
    LastRotateZ := Puzz3DDraw.RotateZ.Value;
{    if abs(LastRotateX)>1800 then
    begin
      if abs(LastRotateX)<2700 then
      begin
        LastRotateX := 2700+(2700-LastRotateX);
        LastRotateZ := (LastRotateZ+1800) mod 3600;
        LastRotateY := (LastRotateY+1800) mod 3600;
      end;
    end
    else
    if abs(LastRotateX)>900 then
    begin
      LastRotateX := 900-(LastRotateX-900);
      LastRotateZ := (LastRotateZ+1800) mod 3600;
      LastRotateY := (LastRotateY+1800) mod 3600;
    end;
    Puzz3DDraw.RotateX.Value := LastRotateX;
    Puzz3DDraw.RotateY.Value := LastRotateY;
    Puzz3DDraw.RotateZ.Value := LastRotateZ;
}
    LastX := X;
    LastY := Y;
  end;
  if Button = mbRight then
    Puzz3DDraw.RightMouseDown := true;

  SetMousePieceNr(X,Y);
(*
  if button = mbRight then
    if assigned(FOnMouseOverPieceAction) then
      FOnMouseOverPieceAction(MousePieceNr);
*)
  if Button = mbRight then
    if assigned(FOnRightMouseDown) then
      FOnRightMouseDown(X,Y);
end;

procedure TPuzzel3DViewFrame.FormMouseUp(Sender: TObject; Button: TMouseButton;
  Shift: TShiftState; X, Y: integer);
begin
  RotateX.Position := 1800;
  Puzz3DDraw.BlokRotate.X := 1800;
  RotateY.Position := 1800;
  Puzz3DDraw.BlokRotate.Y := 1800;
  
  SetMousePieceNr(X,Y);
  MouseDown := false;

  if Button = mbRight then
  begin
    Puzz3DDraw.RightMouseDown := false;
    if assigned(FOnRightMouseUp) then
      FOnRightMouseUp(X,Y);
  end;
end;

procedure TPuzzel3DViewFrame.FormMouseMove(Sender: TObject; Shift: TShiftState; X,Y: integer);
//var
//  DeltaRotateY : integer;
//  DeltaY       : integer;
begin
  if ssLeft in Shift then
  begin
//    Puzz3DDraw.RotateY.Value := (7200+LastX-(X*5)) mod 3600;
//    Puzz3DDraw.RotateX.Value := (7200+LastY+(Y*5)) mod 3600;
//    DeltaY := (LastX-X)*5;
//    DeltaRotateY := trunc(DeltaY {*Cos(LastRotateX / 1800 * pi)});
//    Puzz3DDraw.RotateY.Value := (7200+LastRotateY+DeltaRotateY                              ) mod 3600;
//    Puzz3DDraw.RotateZ.Value := (7200+LastRotateZ-trunc(DeltaY*Sin(LastRotateX / 1800 * pi))) mod 3600;
//    Puzz3DDraw.RotateX.Value := (7200+LastRotateZ-trunc(DeltaY*Sin(LastRotateX / 1800 * pi))) mod 3600;


//    Puzz3DDraw.RotateX.Value := (7200+trunc((LastRotateX-1800)*Cos(-DeltaRotateY / 1800 * pi){+LastRotateZ*Sin(DeltaRotateY / 1800 * pi)}){-(LastY-Y)*5}) mod 3600;
//    Puzz3DDraw.RotateZ.Value := (7200+trunc(LastRotateX*Sin(DeltaRotateY / 1800 * pi)+LastRotateZ*Cos(DeltaRotateY / 1800 * pi)){-(LastY-Y)*5}) mod 3600;

    Puzz3DDraw.RotateX.Value := (7200+LastRotateX+(LastY-Y)*3) mod 3600;
    Puzz3DDraw.RotateY.Value := (7200+LastRotateY-(LastX-X)*3) mod 3600;
//    Rotate3DMatrix2(Puzz3DDraw.NewRotationMatrix,Yas,(7200+(LastX-X)*3) mod 3600);
//    Rotate3DMatrix2(Puzz3DDraw.NewRotationMatrix,Xas,(7200-(LastY-Y)*3) mod 3600);
//    LastX := X;
//    LastY := Y;



{
      |/
   X--+--
     /|
    Z Y
}
  end;
  SetMousePieceNr(X,Y);

  if ssRight in Shift then
    if assigned(FOnRightMouseDrag) then
      FOnRightMouseDrag(X,Y);
end;

constructor TPuzzel3DViewFrame.Create(AOwner: TComponent);
begin
  inherited;

  OriginalPanel1Width  := ControlPanel3D.Width;
  OriginalPanel1Height := ControlPanel3D.Height;

  Init3DMatrix(SaveMatrix1);
  Rotate3DMatrix2(SaveMatrix1,Xas,150);
  Rotate3DMatrix2(SaveMatrix1,Yas,300);
  Rotate3DMatrix2(SaveMatrix1,Zas,080);
  Init3DMatrix(SaveMatrix2);
  Rotate3DMatrix2(SaveMatrix2,Xas,3000);
  Rotate3DMatrix2(SaveMatrix2,Yas,3300);
  Rotate3DMatrix2(SaveMatrix2,Zas,3400);
end;

procedure TPuzzel3DViewFrame.ZoomChange(Sender: TObject);
begin
{  if Sender=Zoom then
    Puzz3DDraw.AutoZoom.Value := false;}
end;

procedure TPuzzel3DViewFrame.SetPos(var SP1,SP2 : AlleStukjesPositiesType);
begin
  Puzz3DDraw.SetNewPos(SP1,SP2);
  Puzz3DDraw.SetStukDelta := true;
  Puzz3DDraw.DoRedraw := 2;
end;

procedure TPuzzel3DViewFrame.AutoRotateXClick(Sender: TObject);
begin
(*
  if AutoRotateX.Down then
  begin
    RotateX.Width := RotateX.Width-RotateSpeedX.Width;
    RotateX.Left  := RotateX.Left +RotateSpeedX.Width;
  end
  else
  begin
    RotateX.Width := RotateX.Width+RotateSpeedX.Width;
    RotateX.Left  := RotateX.Left -RotateSpeedX.Width;
  end;
*)
  RotateSpeedX.Visible := AutoRotateX.Down;
  RotateX.Visible      := not AutoRotateX.Down;
end;

procedure TPuzzel3DViewFrame.AutoRotateYClick(Sender: TObject);
begin
(*
  if AutoRotateY.Down then
  begin
    RotateY.Width := RotateY.Width-RotateSpeedY.Width;
    RotateY.Left  := RotateY.Left +RotateSpeedY.Width;
  end
  else
  begin
    RotateY.Width := RotateY.Width+RotateSpeedY.Width;
    RotateY.Left  := RotateY.Left -RotateSpeedY.Width;
  end;
*)
  RotateSpeedY.Visible := AutoRotateY.Down;
  RotateY.Visible      := not AutoRotateY.Down;
end;

procedure TPuzzel3DViewFrame.AutoRotateZClick(Sender: TObject);
begin
(*
  if AutoRotateZ.Down then
  begin
    RotateZ.Width := RotateZ.Width-RotateSpeedZ.Width;
    RotateZ.Left  := RotateZ.Left +RotateSpeedZ.Width;
  end
  else
  begin
    RotateZ.Width := RotateZ.Width+RotateSpeedZ.Width;
    RotateZ.Left  := RotateZ.Left -RotateSpeedZ.Width;
  end;
*)
  RotateSpeedZ.Visible := AutoRotateZ.Down;
  RotateZ.Visible      := not AutoRotateZ.Down;
end;

(* SlowDraw
begin
  Puzz3DDraw.DoShowMode := true;
  Puzz3DDraw.DoRedraw := true;
end;
*)

procedure TPuzzel3DViewFrame.SetOnMouseOverPiece(const Value: TMouseOverPieceProc);
begin
  FOnMouseOverPiece := Value;
end;

procedure TPuzzel3DViewFrame.CMMouseLeave(var Message: TMessage);
begin
  Puzz3DDraw.MouseOverView := false;
end;

procedure TPuzzel3DViewFrame.SetOnRightMouseDown(const Value: TMouseCoordinatesProc);
begin
  FOnRightMouseDown := Value;
end;

procedure TPuzzel3DViewFrame.SetOnRightMouseDrag(const Value: TMouseCoordinatesProc);
begin
  FOnRightMouseDraG := Value;
end;

procedure TPuzzel3DViewFrame.SetOnRightMouseUp(const Value: TMouseCoordinatesProc);
begin
  FOnRightMouseUp := Value;
end;

procedure TPuzzel3DViewFrame.TextureButtonClick(Sender: TObject);
begin
  if not UseTextures then
    UseTextures := true
  else
    if TextureNr<ImageList1.Count-1 then
      inc(TextureNr)
    else
    begin
      TextureNr := 0;
      UseColor := not UseColor;
      if UseColor then
        UseLight := not UseLight;
      if UseLight then
        UseTextures := false;
    end;
end;

const
  OpenGLConstructionMessageShown : boolean = false;

procedure TPuzzel3DViewFrame.OpenGLButtonClick(Sender: TObject);
begin
  if not OpenGLConstructionMessageShown then
  begin
    Application.MessageBox('OpenGL support was still under construction in this release and is not fully functional. '+
                           'You could check http://www.puzzle.cx for a newer version of Puzzlesolver 3D.','Information',IDOK-IDCANCEL);
    OpenGLConstructionMessageShown := true;
  end;

  TextureButton.Enabled := Puzz3DDraw.DoOpenGLLinkVar.Value;
end;

procedure TPuzzel3DViewFrame.Panel2MouseDown(Sender: TObject;
  Button: TMouseButton; Shift: TShiftState; X, Y: Integer);
begin
  case Button of
    mbLeft:  Puzz3DDraw.NewRotationMatrix := SaveMatrix1;
    mbRight: SaveMatrix1 := Puzz3DDraw.NewRotationMatrix;
  end;
end;

procedure TPuzzel3DViewFrame.Panel3MouseDown(Sender: TObject;
  Button: TMouseButton; Shift: TShiftState; X, Y: Integer);
begin
  case Button of
    mbLeft:  Puzz3DDraw.NewRotationMatrix := SaveMatrix2;
    mbRight: SaveMatrix2 := Puzz3DDraw.NewRotationMatrix;
  end;
end;

procedure TPuzzel3DViewFrame.Panel1Click(Sender: TObject);
begin
  Init3DMatrix(Puzz3DDraw.NewRotationMatrix);
end;

procedure TPuzzel3DViewFrame.RotateXScroll(Sender: TObject;
  ScrollCode: TScrollCode; var ScrollPos: Integer);
begin
  if ScrollCode=scEndScroll then
  begin
    ScrollPos := 1800;
    Puzz3DDraw.BlokRotate.X := 1800;
  end;
end;

procedure TPuzzel3DViewFrame.RotateYScroll(Sender: TObject;
  ScrollCode: TScrollCode; var ScrollPos: Integer);
begin
  if ScrollCode=scEndScroll then
  begin
    ScrollPos := 1800;
    Puzz3DDraw.BlokRotate.Y := 1800;
  end;
end;

procedure TPuzzel3DViewFrame.RotateZScroll(Sender: TObject;
  ScrollCode: TScrollCode; var ScrollPos: Integer);
begin
  if ScrollCode=scEndScroll then
  begin
    ScrollPos := 1800;
    Puzz3DDraw.BlokRotate.Z := 1800;
  end;
end;

procedure TPuzzel3DViewFrame.ScrollBar1Change(Sender: TObject);
var
  A,B       : integer;
  NewMatrix : T3DMatrix;
  Len       : Double;

  function GetLen(P : punt3D) : Double;
  begin
    Result := sqrt(P.X*P.X+P.Y*P.Y);
    Result := sqrt(Result*Result+P.Z*P.Z);
  end;

begin
  A := 100-ScrollBar1.Position;
  B :=     ScrollBar1.Position;

  Len := GetLen(SaveMatrix1[1]);
  writeln(len);
  Len := GetLen(SaveMatrix2[1]);
  NewMatrix[1].X := (SaveMatrix1[1].X*A+SaveMatrix2[1].X*B) div 100;
  NewMatrix[1].Y := (SaveMatrix1[1].Y*A+SaveMatrix2[1].Y*B) div 100;
  NewMatrix[1].Z := (SaveMatrix1[1].Z*A+SaveMatrix2[1].Z*B) div 100;
  len := Len/GetLen(NewMatrix[1]);
  NewMatrix[1].X := trunc(NewMatrix[1].X*Len);
  NewMatrix[1].Y := trunc(NewMatrix[1].Y*Len);
  NewMatrix[1].Z := trunc(NewMatrix[1].Z*Len);
  Len := GetLen(NewMatrix[1]);
  writeln(len);

  Len := GetLen(SaveMatrix1[2]);
  NewMatrix[2].X := (SaveMatrix1[2].X*A+SaveMatrix2[2].X*B) div 100;
  NewMatrix[2].Y := (SaveMatrix1[2].Y*A+SaveMatrix2[2].Y*B) div 100;
  NewMatrix[2].Z := (SaveMatrix1[2].Z*A+SaveMatrix2[2].Z*B) div 100;
  len := Len/GetLen(NewMatrix[2]);
  NewMatrix[2].X := trunc(NewMatrix[2].X*Len);
  NewMatrix[2].Y := trunc(NewMatrix[2].Y*Len);
  NewMatrix[2].Z := trunc(NewMatrix[2].Z*Len);

  
  Len := GetLen(SaveMatrix1[3]);
  NewMatrix[3].X := (SaveMatrix1[3].X*A+SaveMatrix2[3].X*B) div 100;
  NewMatrix[3].Y := (SaveMatrix1[3].Y*A+SaveMatrix2[3].Y*B) div 100;
  NewMatrix[3].Z := (SaveMatrix1[3].Z*A+SaveMatrix2[3].Z*B) div 100;
  len := Len/GetLen(NewMatrix[3]);
  NewMatrix[3].X := trunc(NewMatrix[3].X*Len);
  NewMatrix[3].Y := trunc(NewMatrix[3].Y*Len);
  NewMatrix[3].Z := trunc(NewMatrix[3].Z*Len);

  Puzz3DDraw.NewRotationMatrix := NewMatrix;
end;

end.





