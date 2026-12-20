unit PuzzEditFrame;

interface

uses
  Windows, Messages, SysUtils, Classes, Graphics, Controls, Forms, Dialogs,
  StdCtrls, Buttons, AKColors, ComCtrls,
  PuzzSolverUnit,
  AKTypes,
  AKEditRaster, ExtCtrls,
  Puzz3DViewFrame;

type
  TPuzzelEditFrame = class(TFrame)
    EditPanel: TPanel;
    EditTrackBarZ: TTrackBar;
    EditRaster: TEditRaster;
    EditTabControl: TPageControl;
    TabSize: TTabSheet;
    TabTools: TTabSheet;
    ToolsTabPanel: TPanel;
    ToolsSymX: TSpeedButton;
    ToolsSymY: TSpeedButton;
    ToolsSymZ: TSpeedButton;
    ToolsStreamX: TSpeedButton;
    ToolsStreamY: TSpeedButton;
    ToolsStreamZ: TSpeedButton;
    TabTransform: TTabSheet;
    TransformTabPanel: TPanel;
    MoveGroup: TGroupBox;
    MoveBack: TSpeedButton;
    MoveFront: TSpeedButton;
    MoveLabelZ: TLabel;
    MoveLabelY: TLabel;
    MoveUp: TSpeedButton;
    MoveDown: TSpeedButton;
    MoveLeft: TSpeedButton;
    MoveRight: TSpeedButton;
    MoveLabelX: TLabel;
    RotateGroup: TGroupBox;
    RotateLabelZ: TLabel;
    RotateLabelY: TLabel;
    RotateLabelX: TLabel;
    RotateXUp: TSpeedButton;
    RotateXDown: TSpeedButton;
    RotateYRight: TSpeedButton;
    RotateYLeft: TSpeedButton;
    RotateZLeft: TSpeedButton;
    RotateZRight: TSpeedButton;
    MirrorGroup: TGroupBox;
    MirrorY: TSpeedButton;
    MirrorZ: TSpeedButton;
    MirrorX: TSpeedButton;
    SizeScrollX: TScrollBar;
    SizeScrollY: TScrollBar;
    SizeScrollZ: TScrollBar;
    SizeEditX: TEdit;
    SizeEditY: TEdit;
    SizeEditZ: TEdit;
    SizeLabelX: TLabel;
    SizeLabelY: TLabel;
    SizeLabelZ: TLabel;

    procedure MoveLeftClick(Sender: TObject);
    procedure MoveRightClick(Sender: TObject);
    procedure MoveUpClick(Sender: TObject);
    procedure MoveDownClick(Sender: TObject);
    procedure MoveFrontClick(Sender: TObject);
    procedure MoveBackClick(Sender: TObject);

    procedure RotateXUpClick(Sender: TObject);
    procedure RotateXDownClick(Sender: TObject);
    procedure RotateYLeftClick(Sender: TObject);
    procedure RotateYRightClick(Sender: TObject);
    procedure RotateZLeftClick(Sender: TObject);
    procedure RotateZRightClick(Sender: TObject);

    procedure MirrorXClick(Sender: TObject);
    procedure MirrorYClick(Sender: TObject);
    procedure MirrorZClick(Sender: TObject);

    procedure EditRasterMouseMove(Sender: TObject; Shift: TShiftState; X,
      Y: Integer);
    procedure EditRasterChange(Sender: TObject);
    procedure Button1Click(Sender: TObject);

  private
    ColorIndex : integer;

//    procedure PickColorChange(Sender: TObject);
    { Private declarations }
  public
    { Public declarations }
    EditChangedBool : ^boolean;

    procedure DoInit;
    procedure SetPuzzelData(Obj: PObject3DRecord; Color: integer; EditSize : boolean = true);
    procedure Update3DViewLinks(Puzz3DView : TPuzzel3DViewFrame);
  end;

implementation


uses

  AKVarLink,
  PuzzDef;

{$R *.DFM}
procedure TPuzzelEditFrame.DoInit;
begin
  SizeScrollX.Max := PuzzelMaxX;
  SizeScrollY.Max := PuzzelMaxY;
  SizeScrollZ.Max := PuzzelMaxZ;

{  ColorFrame.OnPickColorChange := PickColorChange;}

  EditRaster.ZPos.AddVarLink(TTrackBarLink.Create(EditTrackBarZ,tbvPosInvert));
  EditRaster.ZSize.AddVarLink(TTrackBarLink.Create(EditTrackBarZ,tbvMaxInvert));

  EditRaster.XSize.AddVarLink(TScrollBarLink.Create(SizeScrollX,sbvPos));
  EditRaster.YSize.AddVarLink(TScrollBarLink.Create(SizeScrollY,sbvPos));
  EditRaster.ZSize.AddVarLink(TScrollBarLink.Create(SizeScrollZ,sbvPos));

  EditRaster.XSize.AddVarLink(TEditTextLink.Create(SizeEditX));
  EditRaster.YSize.AddVarLink(TEditTextLink.Create(SizeEditY));
  EditRaster.ZSize.AddVarLink(TEditTextLink.Create(SizeEditZ));

  EditRaster.SymX.AddVarLink(TSpeedButtonDownLink.Create(ToolsSymX));
  EditRaster.SymY.AddVarLink(TSpeedButtonDownLink.Create(ToolsSymY));
  EditRaster.SymZ.AddVarLink(TSpeedButtonDownLink.Create(ToolsSymZ));

  EditRaster.StreamX.AddVarLink(TSpeedButtonDownLink.Create(ToolsStreamX));
  EditRaster.StreamY.AddVarLink(TSpeedButtonDownLink.Create(ToolsStreamY));
  EditRaster.StreamZ.AddVarLink(TSpeedButtonDownLink.Create(ToolsStreamZ));

  EditTabControl.ActivePage := TabSize;
end;

procedure TPuzzelEditFrame.MoveLeftClick (Sender: TObject);begin EditRaster.DoMove(-1, 0, 0); end;
procedure TPuzzelEditFrame.MoveRightClick(Sender: TObject);begin EditRaster.DoMove( 1, 0, 0); end;
procedure TPuzzelEditFrame.MoveUpClick   (Sender: TObject);begin EditRaster.DoMove( 0,-1, 0); end;
procedure TPuzzelEditFrame.MoveDownClick (Sender: TObject);begin EditRaster.DoMove( 0, 1, 0); end;
procedure TPuzzelEditFrame.MoveFrontClick(Sender: TObject);begin EditRaster.DoMove( 0, 0,-1); end;
procedure TPuzzelEditFrame.MoveBackClick (Sender: TObject);begin EditRaster.DoMove( 0, 0, 1); end;

procedure TPuzzelEditFrame.RotateXUpClick   (Sender: TObject);begin EditRaster.DoRotate(12); end;
procedure TPuzzelEditFrame.RotateXDownClick (Sender: TObject);begin EditRaster.DoRotate(4 ); end;
procedure TPuzzelEditFrame.RotateYLeftClick (Sender: TObject);begin EditRaster.DoRotate(16); end;
procedure TPuzzelEditFrame.RotateYRightClick(Sender: TObject);begin EditRaster.DoRotate(22); end;
procedure TPuzzelEditFrame.RotateZLeftClick (Sender: TObject);begin EditRaster.DoRotate(3 ); end;
procedure TPuzzelEditFrame.RotateZRightClick(Sender: TObject);begin EditRaster.DoRotate(1 ); end;

procedure TPuzzelEditFrame.MirrorXClick(Sender: TObject); begin EditRaster.DoMirror(0); end;
procedure TPuzzelEditFrame.MirrorYClick(Sender: TObject); begin EditRaster.DoMirror(1); end;
procedure TPuzzelEditFrame.MirrorZClick(Sender: TObject); begin EditRaster.DoMirror(2); end;

(*
procedure TPuzzelEditFrame.PickColorChange(Sender: TObject);
begin
{  ColorTable[ColorIndex] := ColorFrame.PickColor;}
  EditRaster.Invalidate;
end;
*)

procedure TPuzzelEditFrame.SetPuzzelData(Obj: PObject3DRecord; Color: integer; EditSize : boolean = true);
begin
  ColorIndex := Color;
  EditRaster.SetObj(Obj,Color,(Obj<>Nil) and not ThePuzzle.SolveAnalyzed);
  EditTabControl.Visible := (Obj<>Nil) and not ThePuzzle.SolveAnalyzed;
  EditTabControl.ActivePage := TabSize;
{  ColorFrame.PickColor := ColorTable[Color];}
  EditRaster.Invalidate;

  SizeScrollX.Enabled := EditSize;
  SizeScrollY.Enabled := EditSize;
  SizeScrollZ.Enabled := EditSize;
  SizeEditX.Enabled := EditSize;
  SizeEditY.Enabled := EditSize;
  SizeEditZ.Enabled := EditSize;

  EditChangedBool := nil;
end;

procedure TPuzzelEditFrame.EditRasterMouseMove(Sender: TObject;
  Shift: TShiftState; X, Y: Integer);
begin
  EditTrackBarZ.SetFocus;
end;

procedure TPuzzelEditFrame.EditRasterChange(Sender: TObject);
begin
  ThePuzzle.Modified := tmEdit;
  if Assigned(EditChangedBool) then
    EditChangedBool^ := true;
end;

procedure TPuzzelEditFrame.Button1Click(Sender: TObject); begin EditRaster.DoTrim; end;

procedure TPuzzelEditFrame.Update3DViewLinks(Puzz3DView: TPuzzel3DViewFrame);
begin
  Puzz3DView.OnRightMouseUp   := nil;
  Puzz3DView.OnRightMouseDown := nil;
  Puzz3DView.OnRightMouseDrag := nil;
end;

end.
