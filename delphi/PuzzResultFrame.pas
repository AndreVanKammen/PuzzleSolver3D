unit PuzzResultFrame;

interface

uses
  Windows, Messages, SysUtils, Classes, Graphics, Controls, Forms, Dialogs,
  StdCtrls, Buttons, PuzzEditFrame;

type
  TPuzzelResultFrame = class(TFrame)
    ResultBtn: TSpeedButton;
    EdgeBtn: TSpeedButton;
    procedure UpdateVCLAction(Sender: TObject);

  private
    { Private declarations }
  public
    { Public declarations }
    Editor : TPuzzelEditFrame;

    procedure DoInit;
    procedure UpdateVCL;
  end;

implementation

uses
  PuzzSolverUnit,
  PuzzDef,
  AKTypes,
  AKEditRaster,
  AKColors;

{$R *.DFM}

procedure TPuzzelResultFrame.DoInit;
begin
end;

procedure TPuzzelResultFrame.UpdateVCL;
begin
  if ResultBtn.Down then
    Editor.SetPuzzelData(@ThePuzzle.ResultObj,1)
  else
  begin
    if not ThePuzzle.EdgeObjEdited then
      ThePuzzle.SetDefaultEdgeObj(false);
    Editor.SetPuzzelData(@ThePuzzle.EdgeObj,2, false);
    Editor.EditChangedBool := @ThePuzzle.EdgeObjEdited;
  end;
end;

procedure TPuzzelResultFrame.UpdateVCLAction(Sender: TObject);
begin
  UpdateVCL;
end;

end.
