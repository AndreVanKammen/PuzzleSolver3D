unit PuzzPiecesFrame;

interface

uses
  Windows, Messages, SysUtils, Classes, Graphics, Controls, Forms, Dialogs,
  StdCtrls, Buttons, PuzzEditFrame;

type
  TPuzzelPiecesFrame = class(TFrame)
    SpeedButtonNewPiece: TSpeedButton;
    SpeedButtonCopyPiece: TSpeedButton;
    SpeedButtonDeletePiece: TSpeedButton;
    CurrentPieceCombo: TListBox;

    procedure SpeedButtonNewPieceClick(Sender: TObject);
    procedure SpeedButtonCopyPieceClick(Sender: TObject);
    procedure SpeedButtonDeletePieceClick(Sender: TObject);

    procedure CurrentPieceComboChange(Sender: TObject);
    procedure CurrentPieceComboDrawItem(Control: TWinControl; Index: Integer; Rect: TRect; pState: TOwnerDrawState);
    procedure CurrentPieceComboMouseMove(Sender: TObject;
      Shift: TShiftState; X, Y: Integer);
    procedure CurrentPieceComboMouseDown(Sender: TObject;
      Button: TMouseButton; Shift: TShiftState; X, Y: Integer);

  private
    { Private declarations }
    ActivePiece : integer;
    procedure SetPuzzelStukje(NewIndex: byte);
  public
    { Public declarations }
    Editor : TPuzzelEditFrame;

    procedure DoInit;
    procedure UpdateVCL(NewPiece : integer = -1);
  end;

implementation

uses
  PuzzSolverUnit,
  PuzzDef,
  AKTypes,
  AKEditRaster,
  AKColors;

{$R *.DFM}

procedure TPuzzelPiecesFrame.DoInit;
begin
end;

procedure TPuzzelPiecesFrame.UpdateVCL(NewPiece : integer = -1);
begin
  if NewPiece=-1 then
    NewPiece := ActivePiece;

  SetPuzzelStukje(NewPiece);
  
  SpeedButtonNewPiece.Enabled    := (ThePuzzle.PieceCount<MaxStukjes) and
                                     not ThePuzzle.SolveAnalyzed;
  SpeedButtonCopyPiece.Enabled   := (ThePuzzle.PieceCount>0         ) and
                                    (ThePuzzle.PieceCount<MaxStukjes) and
                                     not ThePuzzle.SolveAnalyzed;
  SpeedButtonDeletePiece.Enabled := (ThePuzzle.PieceCount>0         ) and
                                     not ThePuzzle.SolveAnalyzed;
end;

procedure TPuzzelPiecesFrame.SpeedButtonNewPieceClick(Sender: TObject);
begin
  inc(ThePuzzle.PieceCount);
  UpdateVCL(ThePuzzle.PieceCount);
  ThePuzzle.Modified := tmEdit;
end;

procedure TPuzzelPiecesFrame.SpeedButtonCopyPieceClick(Sender: TObject);
var
  tel : integer;
begin
  if ActivePiece<>0 then
  if assigned(ThePuzzle.PieceObj[ActivePiece].Data) then
  with ThePuzzle.PieceObj[succ(ThePuzzle.PieceCount)] do
  begin
    Max := ThePuzzle.PieceObj[ActivePiece].Max;
    GetObjData(ThePuzzle.PieceObj[succ(ThePuzzle.PieceCount)]);

    for tel := 0 to GetDataSize(Max)-1 do
      if ThePuzzle.PieceObj[ActivePiece].Data[Tel]<>0 then
        Data[Tel] := ThePuzzle.PieceCount+1;

    inc(ThePuzzle.PieceCount);
  end;
  UpdateVCL(ThePuzzle.PieceCount);
  ThePuzzle.Modified := tmEdit;
end;

procedure TPuzzelPiecesFrame.SpeedButtonDeletePieceClick(Sender: TObject);
begin
  with ThePuzzle do
  begin
    with PieceObj[ActivePiece] do
      FreeMem(Data,GetDataSize(Max));

    if ActivePiece < PieceCount then
      Move(PieceObj[ActivePiece+1],
               PieceObj[ActivePiece],
               (PieceCount-ActivePiece)*SizeOf(PieceObj[1]))
    else
      if ActivePiece>2 then
        dec(ActivePiece);

    fillchar(PieceObj[PieceCount],Sizeof(TObject3Drecord),0);
    dec(PieceCount);
    UpdateVCL(ThePuzzle.PieceCount);
  end;
  ThePuzzle.Modified := tmEdit;
end;

procedure TPuzzelPiecesFrame.CurrentPieceComboChange(Sender: TObject);
begin
{  MnuEditUndo.Enabled := false;
  TButtUndo.Enabled := false;!!!!!!!!}
  SetPuzzelStukje(CurrentPieceCombo.ItemIndex+1);
end;

procedure TPuzzelPiecesFrame.CurrentPieceComboDrawItem(Control: TWinControl;
  Index: Integer; Rect: TRect; pState: TOwnerDrawState);
begin
  with CurrentPieceCombo,Canvas do
  begin
    Pen.Width   := 1;
    Pen.Style   := psSolid;
    Pen.Color   := ColorTable[Index+1];
    Brush.Style := bsSolid;
    Font.Color  := clBlack;
    if odSelected in pState then
    begin
      Brush.Color := clBlack;
      Font.style  := [fsBold];
      Font.Color  := clYellow;
      Pen.Color   := clBlack;
    end
    else
    begin
      Brush.Color := ColorTable[Index+1];
      Font.style  := [];
    end;

    Rectangle(Rect.Left,Rect.Top,Rect.Right-1,Rect.Bottom-1);
    Brush.Style := bsClear;
    TextOut(Rect.Left+1,Rect.Top-1,IntToStr(Index+1));
  end;
end;

procedure TPuzzelPiecesFrame.SetPuzzelStukje(NewIndex : byte);
var
  Tel : integer;
begin
  with ThePuzzle do
  begin
    if CurrentPieceCombo.Items.Count<>PieceCount then
    with CurrentPieceCombo do
    begin
      Clear;
      for tel := 1 to PieceCount do
        Items.Add(' '+IntToStr(Tel));
    end;

    if (NewIndex<=0) or (NewIndex>PieceCount)  then
      NewIndex := 1;

    CurrentPieceCombo.ItemIndex := NewIndex-1;
    CurrentPieceCombo.Enabled   := PieceCount > 0;
    CurrentPieceCombo.Invalidate;
    if (PieceCount > 0) and (NewIndex>0) then
    begin
      ActivePiece := NewIndex;
      Editor.SetPuzzelData(@ThePuzzle.PieceObj[ActivePiece],ActivePiece);
    end
    else
      Editor.SetPuzzelData(Nil,0);
  end;
end;

procedure TPuzzelPiecesFrame.CurrentPieceComboMouseMove(Sender: TObject;
  Shift: TShiftState; X, Y: Integer);
begin
  if ActivePiece<>CurrentPieceCombo.ItemIndex+1 then
    SetPuzzelStukje(CurrentPieceCombo.ItemIndex+1);
end;

procedure TPuzzelPiecesFrame.CurrentPieceComboMouseDown(Sender: TObject;
  Button: TMouseButton; Shift: TShiftState; X, Y: Integer);
begin
  if ActivePiece<>CurrentPieceCombo.ItemIndex+1 then
    SetPuzzelStukje(CurrentPieceCombo.ItemIndex+1);
end;

end.
