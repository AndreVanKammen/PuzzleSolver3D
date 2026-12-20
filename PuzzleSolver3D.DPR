program PuzzleSolver3D;

{%ToDo 'PuzzleSolver3D.todo'}

uses
  Forms,
  Windows,
  SysUtils,

  AKColors             in 'Alg\AKColors.pas' {ColorFrame: TFrame},
  AKTypes              in 'Alg\AKTypes.pas',

  PuzzDef,
  PuzzSplash           in 'PuzzSplash.pas' {SplashForm},
  PuzzMain             in 'PuzzMain.PAS' {PuzSolveForm},
  Puzz3DViewFrame      in 'Puzz3DViewFrame.pas' {Puzzel3DViewFrame},
  PuzzPrefferencesForm in 'PuzzPrefferencesForm.pas' {PreferencesForm},
  Puzz3DThread         in 'Puzz3DThread.pas',
  PuzzPiecesFrame      in 'PuzzPiecesFrame.pas' {PuzzelPiecesFrame: TFrame},
  PuzzSolveFrame       in 'PuzzSolveFrame.pas' {PuzzelSolveFrame: TFrame},
  PuzzEditFrame        in 'PuzzEditFrame.pas' {PuzzelEditFrame: TFrame},
  PuzzleSolutionsClass in 'PuzzleSolutionsClass.pas',
  PuzzPlayFrame        in 'PuzzPlayFrame.pas' {PuzzelPlayFrame: TFrame},
  PuzzAboutForm        in 'PuzzAboutForm.pas' {AboutBox},
  PuzzResultFrame      in 'PuzzResultFrame.pas' {PuzzelResultFrame: TFrame};

{$R *.RES}

begin
  Application.Initialize;
  InitPuzDef;
  if DemoMode then
  begin
    AboutBox := TAboutBox.Create(nil);
    AboutBox.ShowModal;
    FreeAndNil(AboutBox);
  end;

  SplashForm := TSplashForm.Create(nil);
  SplashForm.Show;
  Application.ProcessMessages;

  Application.CreateForm(TPuzSolveForm, PuzSolveForm);
  Application.CreateForm(TPreferencesForm, PreferencesForm);
  Application.CreateForm(TAboutBox, AboutBox);
  Application.Run;

  DonePuzDef;
end.
