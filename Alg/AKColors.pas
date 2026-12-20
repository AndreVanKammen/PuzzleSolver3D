unit AKColors;

interface

uses
  Windows, Messages, SysUtils, Classes, Graphics, Controls, Forms, Dialogs,
  StdCtrls, ExtCtrls, Buttons;

type
  TColorTable = array[0..255] of longint;
var
  ColorTable : TColorTable;
const                                                
  ColorContrast : integer = 8;

type
  TAverageColor = class
    R,G,B   : integer;
    Divider : integer;
    procedure AddRGB(PColor : TColor);
    function GetAverage : TColor;
  end;

  TColorFrame = class(TFrame)
    ColorButtonRandom: TSpeedButton;
    ColorSamplePanel: TPanel;
    ColorEditR: TEdit;
    ColorEditG: TEdit;
    ColorEditB: TEdit;
    ColorLabelB: TLabel;
    ColorLabelG: TLabel;
    ColorLabelR: TLabel;
    ColorScrollR: TScrollBar;
    ColorScrollG: TScrollBar;
    ColorScrollB: TScrollBar;
    ColorDialog: TColorDialog;
    procedure ColorButtonRandomClick(Sender: TObject);
    procedure SetColor(pColor : TColor);
    procedure ColorSamplePanelClick(Sender: TObject);
    procedure ColorScrollBChange(Sender: TObject);
    procedure ColorScrollGChange(Sender: TObject);
    procedure ColorScrollRChange(Sender: TObject);
    procedure UpdateColorScroll;

  private
    { Private declarations }
    RealColor       : TColor;
    PickColorChange : TNotifyEvent;
    HoldColorEvent  : boolean;
  public
  published
    property PickColor : TColor read RealColor write SetColor;
    property OnPickColorChange : TNotifyEvent read PickColorChange write PickColorChange;
    { Public declarations }
  end;

function ChangeColor(PColor : longint; Num : byte) : longint;

implementation

{$R *.DFM}

{ TColorFrame }

procedure TColorFrame.SetColor(pColor: TColor);
begin
  RealColor := pColor;
  ColorSamplePanel.Color := pColor;
  UpdateColorScroll;
end;

procedure TColorFrame.ColorScrollRChange(Sender: TObject);
begin
  ColorEditR.Text := IntToStr(ColorScrollR.Position);
  ColorSamplePanel.Color := (cardinal(ColorSamplePanel.Color) and $FFFFFF00) or cardinal(ColorScrollR.Position);
  RealColor := ColorSamplePanel.Color;
  if not HoldColorEvent and  assigned(PickColorChange) then
    PickColorChange(Self);
end;

procedure TColorFrame.ColorScrollGChange(Sender: TObject);
begin
  ColorEditG.Text := IntToStr(ColorScrollG.Position);
  ColorSamplePanel.Color := (cardinal(ColorSamplePanel.Color) and $FFFF00FF) or cardinal(ColorScrollG.Position shl 8);
  RealColor := ColorSamplePanel.Color;
  if not HoldColorEvent and  assigned(PickColorChange) then
    PickColorChange(Self);
end;

procedure TColorFrame.ColorScrollBChange(Sender: TObject);
begin
  ColorEditB.Text := IntToStr(ColorScrollB.Position);
  ColorSamplePanel.Color := (cardinal(ColorSamplePanel.Color) and $FF00FFFF) or cardinal(ColorScrollB.Position shl 16);
  RealColor := ColorSamplePanel.Color;
  if not HoldColorEvent and assigned(PickColorChange) then
    PickColorChange(Self);
end;

procedure TColorFrame.ColorButtonRandomClick(Sender: TObject);
begin
  HoldColorEvent := true;
  ColorScrollR.Position := Random(256);
  ColorScrollG.Position := Random(256);
  ColorScrollB.Position := Random(256);
  HoldColorEvent := false;
  if assigned(PickColorChange) then
    PickColorChange(Self);
end;

procedure TColorFrame.UpdateColorScroll;
begin
  HoldColorEvent := true;
  ColorScrollR.Position := (ColorSamplePanel.Color and $0000FF);
  ColorScrollG.Position := (ColorSamplePanel.Color and $00FF00) shr 8;
  ColorScrollB.Position := (ColorSamplePanel.Color and $FF0000) shr 16;
  HoldColorEvent := false;
end;

procedure TColorFrame.ColorSamplePanelClick(Sender: TObject);
begin
  ColorDialog.Color := ColorSamplePanel.Color;
  ColorDialog.Execute;
  ColorSamplePanel.Color := ColorDialog.Color;
  RealColor := ColorSamplePanel.Color;
  UpdateColorScroll;
  if assigned(PickColorChange) then
    PickColorChange(Self);
end;


function ChangeColor(PColor : longint; Num : byte) : longint;
var
  C : packed Record
    R,G,B,W : byte;
  end absolute PColor;
begin
  Num := Num*ColorContrast;
  if C.R > Num then dec(C.R,Num) else C.R := 0;
  if C.G > Num then dec(C.G,Num) else C.G := 0;
  if C.B > Num then dec(C.B,Num) else C.B := 0;
  Result := PColor;
end;

procedure CreateDefaultColorTable;
var
  Tel : byte;
begin
  ColorTable[0] := $2F2040;

  ColorTable[01] := $FF0000;
  ColorTable[02] := $00FF00;
  ColorTable[03] := $0000FF;
  ColorTable[04] := $FFFF00;
  ColorTable[05] := $00FFFF;
  ColorTable[06] := $FF00FF;

  ColorTable[07] := $FF7F3F;
  ColorTable[08] := $3FFFBF;
  ColorTable[09] := $7F7FAF;
  ColorTable[10] := $AFAF7F;
  ColorTable[11] := $7FAFAF;
  ColorTable[12] := $AF7FAF;

  ColorTable[13] := $7FAF00;
  ColorTable[14] := $007FAF;
  ColorTable[15] := $AF007F;
  ColorTable[16] := $7F00AF;
  ColorTable[17] := $AF7F00;
  ColorTable[18] := $00FF7F;

  ColorTable[19] := $FFFFFF;

  for tel := 20 to 255 do
    ColorTable[Tel] := ColorTable[Random(17)] xor ColorTable[Tel-1];
end;

{ TAverageColor }

procedure TAverageColor.AddRGB(PColor: TColor);
var
  C : packed Record
    R,G,B,W : byte;
  end absolute PColor;
begin
  inc(R,C.R);
  inc(G,C.G);
  inc(B,C.B);
  inc(Divider);
end;

function TAverageColor.GetAverage: TColor;
var
  C : packed Record
    R,G,B,W : byte;
  end absolute Result;
begin
  C.R := R div Divider;
  C.G := G div Divider;
  C.B := B div Divider;
end;


initialization
  CreateDefaultColorTable;
end.
