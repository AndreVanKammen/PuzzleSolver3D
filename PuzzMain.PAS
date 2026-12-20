unit PuzzMain;

interface

uses
  PuzzDef,
  PuzzSolverUnit,

  PuzzPiecesFrame,
  PuzzResultFrame,
  PuzzSolveFrame,
  PuzzEditFrame,
  Puzz3DViewFrame,

  AKColors,
  AKEditRaster,
  AKVarLink,
  AnimatedImageList,

  SysUtils, Windows, Messages, Classes, Graphics, Controls,
  ToolWin, ImgList, Forms, Dialogs,
  StdCtrls, Buttons, ExtCtrls, Menus, Gauges,  jpeg, ComCtrls,
  PuzzPlayFrame;

type
  TPuzMode = (pmPieces,pmResult,pmSolve,pmPlay);
  TPuzSolveForm = class(TForm)

    AnimatedLogo: TAnimatedImageList;
    AnimateList1: TImageList;
    AnimatePanel: TPanel;

    MainMenu: TMainMenu;
    MnuEdit: TMenuItem;
    MnuEditPieces: TMenuItem;
    MnuEditPreferences: TMenuItem;
    MnuEditResult: TMenuItem;
    MnuEditSolve: TMenuItem;
    MnuEditUndo: TMenuItem;
    MnuFile: TMenuItem;
    MnuFileExit: TMenuItem;
    MnuFileNew: TMenuItem;
    MnuFileOpen: TMenuItem;
    MnuFileSave: TMenuItem;
    MnuFileSaveAs: TMenuItem;
    MnuHelp: TMenuItem;
    MnuHelpAbout: TMenuItem;
    MnuHelpContents: TMenuItem;
    MnuHelpHowToUse: TMenuItem;
    MnuHelpSearch: TMenuItem;
    MnuN1: TMenuItem;
    MnuN2: TMenuItem;
    MnuN3: TMenuItem;
    MnuView3DControl: TMenuItem;
    MnuView: TMenuItem;
    MnuViewEdit: TMenuItem;

    OpenDialog: TOpenDialog;
    SaveDialog: TSaveDialog;

    ShowPanel: TPanel;

    Splitter1: TSplitter;

    StatusLine: TStatusBar;
    TButtOpen: TToolButton;
    TButtPieces: TToolButton;
    TButtResult: TToolButton;
    TButtSave: TToolButton;
    TButtSolve: TToolButton;
    TButtSplit1: TToolButton;
    TButtSplit2: TToolButton;

    ToolBar: TToolBar;
    ToolbarImages: TImageList;
    ToolBarImagesHigh: TImageList;
    ToolBarPanel: TPanel;
    LeftPanel: TPanel;
    ZEdit: TPuzzelEditFrame;
    Z3DView: TPuzzel3DViewFrame;
    ZPieces: TPuzzelPiecesFrame;
    ZSolve: TPuzzelSolveFrame;
    Panel1: TPanel;
    DemoTimer: TTimer;
    PopupMenu: TPopupMenu;
    MnuToolbar: TMenuItem;
    MnuFullScreen: TMenuItem;
    MnuToolbarText: TMenuItem;
    Solutionoutput1: TMenuItem;
    MnuN4: TMenuItem;
    Memo: TMemo;
    HideMemoButton: TButton;
    mnuEditInfo: TMenuItem;
    TButtPlay: TToolButton;
    MnuEditPlay: TMenuItem;
    ToolButton1: TToolButton;
    TButtInfo: TToolButton;
    ZPlay: TPuzzelPlayFrame;
    MnuDebug: TMenuItem;
    Mnu640x480: TMenuItem;
    Mnu800x600: TMenuItem;
    Mnu1024x768: TMenuItem;
    ZResult: TPuzzelResultFrame;

    procedure FormCreate(Sender: TObject);
    procedure ShowHint(Sender: TObject);

    procedure FileNew(Sender: TObject);
    procedure FileOpen(Sender: TObject);
    procedure FileSave(Sender: TObject);
    procedure FileExit(Sender: TObject);

    procedure HelpContents(Sender: TObject);
    procedure HelpSearch(Sender: TObject);
    procedure HelpHowToUse(Sender: TObject);
    procedure HelpAbout(Sender: TObject);

    procedure MnuEditSolveClick(Sender: TObject);
    procedure MnuEditPiecesClick(Sender: TObject);
    procedure MnuEditResultClick(Sender: TObject);
    procedure MnuFileSaveAsClick(Sender: TObject);

    procedure MnuViewEditClick(Sender: TObject);
    procedure MnuView3DControlClick(Sender: TObject);

    procedure MnuEditPreferencesClick(Sender: TObject);

    procedure MnuEditUndoClick(Sender: TObject);
    procedure DemoTimerTimer(Sender: TObject);
    procedure FormDestroy(Sender: TObject);
    procedure Panel1MouseDown(Sender: TObject; Button: TMouseButton;
      Shift: TShiftState; X, Y: Integer);
    procedure Panel1MouseMove(Sender: TObject; Shift: TShiftState; X,
      Y: Integer);
    procedure Panel1MouseUp(Sender: TObject; Button: TMouseButton;
      Shift: TShiftState; X, Y: Integer);
    procedure Z3DViewShowPanelDblClick(Sender: TObject);
    procedure MnuToolbarClick(Sender: TObject);
    procedure MnuFullScreenPopClick(Sender: TObject);
    procedure Z3DViewShowPanelMouseMove(Sender: TObject;
      Shift: TShiftState; X, Y: Integer);
    procedure Z3DViewShowPanelMouseDown(Sender: TObject;
      Button: TMouseButton; Shift: TShiftState; X, Y: Integer);
    procedure MnuToolbarTextClick(Sender: TObject);
    procedure ToolBarDblClick(Sender: TObject);
    procedure Panel1Click(Sender: TObject);
    procedure FormCloseQuery(Sender: TObject; var CanClose: Boolean);
    procedure Solutionoutput1Click(Sender: TObject);
    procedure ZSolveButtStartZoekenClick(Sender: TObject);
    procedure ZSolveUpdateVCLTimerTimer(Sender: TObject);
    procedure HideMemoButtonClick(Sender: TObject);
    procedure mnuEditInfoClick(Sender: TObject);
    procedure MnuEditPlayClick(Sender: TObject);
    procedure FormClose(Sender: TObject; var Action: TCloseAction);
    procedure Mnu640x480Click(Sender: TObject);
    procedure Mnu800x600Click(Sender: TObject);
    procedure Mnu1024x768Click(Sender: TObject);
    procedure Z3DViewScrollBar1Change(Sender: TObject);
    procedure Z3DViewTextureButtonClick(Sender: TObject);

  private

{    FullScreenForm  : TForm;}
    RegistrationIntroShown : boolean;
    DemoString  : string;

    DemoCanvas       : TControlCanvas;
    DemoTextPosition : integer;
    DemoTextWidth    : integer;
    DemoStartX       : integer;
    DemoMouseDown    : boolean;

    SaveWidth   : integer;
    SaveText    : string[50];
    PuzMode     : TPuzMode;

    LastLeft    : integer;
    LastTop     : integer;
    LastWidth   : integer;
    LastHeight  : integer;

    Last3DXPos : integer;
    Last3DYPos : integer;

    IntroTimeOut : integer;

    procedure UpdatePuzzel;
    procedure UpdateDemoMode;

    function  CheckIfSaved : boolean;
    procedure InitForNewPuzzle;
    function OKToSave: boolean;
//    procedure MouseOverPieceProc(PieceNr: integer);
//    procedure MouseOverPieceAction(PieceNr: integer);
    procedure PuzzleAnalyzeResult(Sender: TObject);
    procedure PuzzleSolveFinish(Sender: TObject);
    procedure PuzzleSolveStart(Sender: TObject);
    procedure PuzzleUpdateTracker(Sender: TObject);
    procedure DoShowMemo(const S: string);
    procedure CreateThePuzzle;
  end;

var
  PuzSolveForm: TPuzSolveForm;

implementation

uses
  PuzzSplash,
  PuzzAboutForm,
  PuzzPrefferencesForm;

{$R *.DFM}

procedure TPuzSolveForm.UpdateDemoMode;
begin
  if not DemoMode then
  begin
    DemoString := 'Registered to: '+LicenceName+'   ';
    StatusLine.Panels[0].Text := DemoString;
    DemoTimer.Interval := 50;
  end
  else
    DemoString := OriginalDemoString;

  DemoCanvas := TControlCanvas.Create;
  DemoCanvas.Control := Panel1;
  DemoTimer.Enabled := true;
  Panel1.Visible := true;
  DemoCanvas.Font := Panel1.Font;
  DemoCanvas.Brush.Style := bsSolid;
  DemoCanvas.Brush.Color := Panel1.Color;
  DemoTextPosition := Panel1.Width;
  DemoTextWidth    := DemoCanvas.TextWidth(DemoString);
end;

procedure TPuzSolveForm.InitForNewPuzzle;
begin
  ZSolve.ResetSolver;

  ZEdit.SetPuzzelData(nil,0);
  ZPieces.UpdateVCL;
  ZResult.UpdateVCL;

  if assigned(ThePuzzle) then
    FreeAndNil(ThePuzzle);

  CreateThePuzzle;

  ZSolve.UpdateVCL;
  ZEdit.SetPuzzelData(nil,0);
  ZPieces.UpdateVCL;
  ZResult.UpdateVCL;
  UpdatePuzzel;
end;

function TPuzSolveForm.CheckIfSaved: boolean;
var
  S : PChar;
begin
  Result := not ThePuzzle.BusySolving;
  if not Result then
    ShowMessage('You must stop solving first!')
  else
    if not DemoMode and (ThePuzzle.Modified>tmNotModified) then
    begin
      case ThePuzzle.Modified of
        tmSolve: S := 'Save the solution progress?';
        else     S := 'Save changes to the puzzle?';
      end;
      case Application.MessageBox(S,'Confirm',MB_YESNOCANCEL) of
        IDYES:
        begin
          FileSave(Self);
          Result := ThePuzzle.Modified=tmNotModified;
        end;
        IDNO:  {Just abandon};
        else   Result := false;
      end;
    end;
end;
(*
procedure TPuzSolveForm.MouseOverPieceProc(PieceNr : integer);
begin
  ZSolve.SetMousePiecenr(PieceNr);
end;

procedure TPuzSolveForm.MouseOverPieceAction(PieceNr : integer);
begin
  ZSolve.MouseOverPieceAction(PieceNr);
end;
*)
procedure TPuzSolveForm.PuzzleSolveStart(Sender: TObject);
begin
  ZSolve.SolveFinished;
end;

procedure TPuzSolveForm.PuzzleSolveFinish(Sender: TObject);
begin
  ZSolve.SolveFinished;
end;

procedure TPuzSolveForm.PuzzleUpdateTracker(Sender: TObject);
begin
  ZSolve.SolveUpdateTracker;
end;

procedure TPuzSolveForm.PuzzleAnalyzeResult(Sender: TObject);
begin
  ZSolve.SolveAnalyzeResult;
  ZPlay.SolveAnalyzeResult;
end;

procedure TPuzSolveForm.CreateThePuzzle;
begin
  ThePuzzle := TPuzzle.Create;
  ThePuzzle.OnSolveStart    := PuzzleSolveStart;
  ThePuzzle.OnSolveFinish   := PuzzleSolveFinish;
  ThePuzzle.OnUpdateTracker := PuzzleUpdateTracker;
  ThePuzzle.OnAnalyzeResult := PuzzleAnalyzeResult;
end;

procedure TPuzSolveForm.FormCreate(Sender: TObject);
begin
  InitPuzDef;
  UpdateDemoMode;

  Application.ShowHint := false;
  Application.OnHint := ShowHint;

  CreateThePuzzle;

  {FF wat dingen aan elkaar knopen zodat de andere frampjes weten
   welk frampje ze mogen bedienen}
  ZSolve.Puzz3DDraw := Z3DView;
  ZSolve.Editor := ZEdit;
  ZPlay.Editor := ZEdit;
  ZEdit.DoInit;
  Z3DView.DoInit;
  ZPieces.Editor := ZEdit;
  ZPieces.DoInit;
  ZResult.Editor := ZEdit;
  ZResult.DoInit;
  Z3DView.Puzz3DDraw.EditLink := ZEdit.EditRaster;
(*
  {Flikker die stomme gauge ff in de statusbar dit wil nl. niet designtime}
  Gauge.Parent := StatusLine;
  Gauge.Width := StatusLine.Panels[1].Width-5;
  Gauge.Top   := 3;
  Gauge.Left  := 53;
  Gauge.Height := StatusLine.Height-5;
*)
{  ZEdit.EditRaster.UndoAvail.AddVarLink(TControlEnabledLink.Create(TButtUndo));}
  ZEdit.EditRaster.UndoAvail.AddVarLink(TMenuItemEnabledLink.Create(MnuEditUndo));

  PuzMode := pmResult;
  UpdatePuzzel;
  Application.ProcessMessages;

  if not UserReg.FirstTime then
  begin
    if UserReg.ReadBool('FullScreen') then
    begin
      MnuFullScreenPopClick(Self);
      Application.ProcessMessages;
    end
    else
    begin
      Width             := StrToInt(UserReg.ReadString('FormWidth' ));
      Height            := StrToInt(UserReg.ReadString('FormHeight'));
      Left              := StrToInt(UserReg.ReadString('FormLeft'  ));
      Top               := StrToInt(UserReg.ReadString('FormTop'   ));
    end;
    LeftPanel.Width     := StrToInt(UserReg.ReadString('EditWidth' ));

    OpenDialog.FileName :=          UserReg.ReadString('LastFile'  ) ;

    if (OpenDialog.FileName<>'') and
       FileExists(OpenDialog.FileName) then
    begin
      ThePuzzle.LeesPuzzelIn(OpenDialog.FileName);
{      if ThePuzzle.SolveAnalyzed then
        MnuEditSolveClick(self);}
      UpdatePuzzel;
      OpenDialog.FileName := ExtractFilePath(OpenDialog.FileName);
    end
    else
      OpenDialog.FileName := ExtractFilePath(ParamStr(0));
  end
  else
    OpenDialog.FileName := ExtractFilePath(ParamStr(0));
  OpenDialog.InitialDir := ExtractFilePath(OpenDialog.FileName);
  UpdatePuzzel;
end;

procedure TPuzSolveForm.FormDestroy(Sender: TObject);
begin
  if Assigned(ThePuzzle) then
    FreeAndNil(ThePuzzle);
  if DemoMode then
    DemoCanvas.Free;
  DonePuzDef;
end;

procedure TPuzSolveForm.FormClose(Sender: TObject;
  var Action: TCloseAction);
begin
  UserReg.WriteString('FormLeft'  ,IntToStr(Left           ));
  UserReg.WriteString('FormTop'   ,IntToStr(Top            ));
  UserReg.WriteString('FormWidth' ,IntToStr(Width          ));
  UserReg.WriteString('FormHeight',IntToStr(Height         ));
  UserReg.WriteString('EditWidth' ,IntToStr(LeftPanel.Width));
  UserReg.WriteString('LastFile'  ,ThePuzzle.FileName       );
  UserReg.WriteBool  ('FullScreen',MnuFullScreen.Checked    );
end;

procedure TPuzSolveForm.ShowHint(Sender: TObject);
begin
{  Gauge.Visible      := Application.Hint='';}
  if Application.Hint<>'' then
  begin
    if SaveWidth=0 then
    begin
      SaveWidth := StatusLine.Panels[0].Width;
      SaveText := StatusLine.Panels[0].Text;
    end;
    StatusLine.Panels[0].Width := ClientWidth;
    StatusLine.Panels[0].Bevel := pbNone;
    StatusLine.Panels[0].Text  := Application.Hint;
  end
  else
  begin
    StatusLine.Panels[0].Bevel := pbLowered;
    StatusLine.Panels[0].Width := SaveWidth;
    StatusLine.Panels[0].Text  := SaveText;
    SaveWidth := 0;
  end;
end;

procedure TPuzSolveForm.MnuEditPiecesClick(Sender: TObject);
begin
  PuzMode := pmPieces;
  UpdatePuzzel;
end;

procedure TPuzSolveForm.MnuEditResultClick(Sender: TObject);
begin
  PuzMode := pmResult;
  UpdatePuzzel;
end;

procedure TPuzSolveForm.MnuEditSolveClick(Sender: TObject);
begin
  PuzMode := pmSolve;
  UpdatePuzzel;
end;

procedure TPuzSolveForm.MnuEditPlayClick(Sender: TObject);
begin
  PuzMode := pmPlay;
  UpdatePuzzel;
end;

const
  PlayConstructionMessageShown : boolean = false;
  
procedure TPuzSolveForm.UpdatePuzzel;
begin
  case PuzMode of
    pmPieces:
    begin
      ZSolve.Visible  := false;
      ZPieces.Visible := true;
      ZResult.Visible := false;
      ZEdit.Visible   := true;
      ZPlay.Visible   := false;

      MnuEditPieces.Checked := true;
      TButtPieces.Down      := true;

      Z3DView.Puzz3DDraw.ResetPositions;
      ZPieces.UpdateVCL;
      ZEdit.Update3DViewLinks(Z3DView);
    end;
    pmResult:
    begin
      ZSolve.Visible  := false;
      ZPieces.Visible := false;
      ZResult.Visible := true;
      ZEdit.Visible   := true;
      ZPlay.Visible   := false;

      MnuEditResult.Checked := true;
      TButtResult.Down      := true;

      Z3DView.Puzz3DDraw.ResetPositions;
      ZResult.UpdateVCL;
      ZEdit.Update3DViewLinks(Z3DView);
    end;
    pmSolve:
    begin
      ZSolve.Visible  := true;
      ZPieces.Visible := false;
      ZResult.Visible := false;
      ZEdit.Visible   := false;
      ZPlay.Visible   := false;

      MnuEditSolve.Checked := true;
      TButtSolve.Down := true;

      Z3DView.Puzz3DDraw.ResetPositions;
      ZSolve.UpdateVCL;
      ZSolve.Update3DViewLinks(Z3DView);
    end;
    pmPlay:
    begin
      ZSolve.Visible  := false;
      ZPieces.Visible := false;
      ZResult.Visible := false;
      ZEdit.Visible   := false;
      ZPlay.Visible   := true;

      MnuEditPlay.Checked := true;
      TButtPlay.Down := true;

      Z3DView.Puzz3DDraw.ResetPositions;
      ZPlay.UpdateVCL;
      ZPlay.Update3DViewLinks(Z3DView);
      
      if not PlayConstructionMessageShown then
      begin
        Application.MessageBox('The play option was still under construction in this release and is not fully functional. '+
                               'You could check http://www.puzzle.cx for a newer version of Puzzlesolver 3D.','Information',IDOK-IDCANCEL);
        PlayConstructionMessageShown := true;
      end;
    end;
  end;
  Caption := 'Puzzlesolver 3D';
  if Assigned(ThePuzzle) and (ThePuzzle.FileName<>'') then
    Caption := Caption+' - '+ExtractFileName(ThePuzzle.FileName);
end;

procedure TPuzSolveForm.FileNew(Sender: TObject);
begin
  if CheckIfSaved then
    InitForNewPuzzle;
end;

procedure TPuzSolveForm.FileOpen(Sender: TObject);
begin
  if CheckIfSaved then
  begin
    OpenDialog.FileName := '';
    if OpenDialog.Execute then
    begin
      InitForNewPuzzle;
      ThePuzzle.LeesPuzzelIn(OpenDialog.FileName);
      OpenDialog.InitialDir := ExtractFilePath(OpenDialog.FileName);
      if ThePuzzle.SolveAnalyzed then
        MnuEditSolveClick(self);
      UpdatePuzzel;
    end;
  end;
end;

function TPuzSolveForm.OKToSave : boolean;
begin
  Result := false;
  if ThePuzzle.BusySolving then
    ShowMessage('You have to stop solving before you can save the puzzle!')
  else
    if DemoMode then
      ShowMessage('Sorry, this function is disabled in the demo version!')
    else
      Result := true;
end;

procedure TPuzSolveForm.FileSave(Sender: TObject);
begin
  if OKToSave then
    if ThePuzzle.FileName<>'' then
      ThePuzzle.SavePuzzel(ThePuzzle.FileName)
    else
      MnuFileSaveAsClick(Sender);
end;

procedure TPuzSolveForm.MnuFileSaveAsClick(Sender: TObject);
begin
  SaveDialog.InitialDir := OpenDialog.InitialDir;
  if OKToSave then
  begin
    if ThePuzzle.FileName<>'' then
      SaveDialog.FileName := ChangeFileExt(ThePuzzle.FileName, '.puz');

    if SaveDialog.Execute then
    begin
      if ThePuzzle.FileName<>SaveDialog.FileName then
        if FileExists(SaveDialog.FileName) then
          if Application.MessageBox(@Format('Overwrite %s?',[SaveDialog.FileName])[1],'Confirm',MB_YESNO) <> ID_YES then
            exit;

      SaveDialog.FileName := ChangeFileExt(SaveDialog.FileName, '.puz');
      OpenDialog.InitialDir := ExtractFilePath(SaveDialog.FileName);
      SaveDialog.InitialDir := OpenDialog.InitialDir;

      ThePuzzle.SavePuzzel(SaveDialog.FileName);
    end;
  end;
end;

procedure TPuzSolveForm.FileExit(Sender: TObject);
begin
  Close;
end;

procedure TPuzSolveForm.HelpContents(Sender: TObject);
begin
  Application.HelpCommand(HELP_CONTENTS, 0);
end;

procedure TPuzSolveForm.HelpSearch(Sender: TObject);
const
  EmptyString: PChar = '';
begin
  Application.HelpCommand(HELP_PARTIALKEY, Longint(EmptyString));
end;

procedure TPuzSolveForm.HelpHowToUse(Sender: TObject);
begin
  Application.HelpCommand(HELP_HELPONHELP, 0);
end;

procedure TPuzSolveForm.HelpAbout(Sender: TObject);
begin
  { Add code to show program's About Box }
  AboutBox.ShowModal;
  if AboutBox.ModalResult=mrOK then
    UpdateDemoMode;
end;

procedure TPuzSolveForm.MnuViewEditClick(Sender: TObject);
begin
  MnuViewEdit.Checked   := not MnuViewEdit.Checked;
{  TButtViewEdit.Down    := MnuViewEdit.Checked;}

  Splitter1.Visible     := MnuViewEdit.Checked;
  LeftPanel.Visible     := MnuViewEdit.Checked;
  TButtPieces.Enabled   := MnuViewEdit.Checked;
  TButtResult.Enabled   := MnuViewEdit.Checked;
  TButtSolve.Enabled    := MnuViewEdit.Checked;
  MnuEditPieces.Enabled := MnuViewEdit.Checked;
  MnuEditResult.Enabled := MnuViewEdit.Checked;
  MnuEditSolve.Enabled  := MnuViewEdit.Checked;
end;

procedure TPuzSolveForm.MnuView3DControlClick(Sender: TObject);
begin
  MnuView3DControl.Checked       := not MnuView3DControl.Checked;
{  TButt3DControl.Down            := MnuView3DControl.Checked;}
  Z3DView.ControlPanel3D.Visible := MnuView3DControl.Checked;
  Z3DView.ZoomPanel.Visible      := MnuView3DControl.Checked;
end;

procedure TPuzSolveForm.MnuEditPreferencesClick(Sender: TObject);
begin
  PreferencesForm.Show;
end;

procedure TPuzSolveForm.MnuEditUndoClick(Sender: TObject);
begin
  ZEdit.EditRaster.DoUndo;
end;

procedure TPuzSolveForm.DemoTimerTimer(Sender: TObject);
begin
  DemoTimer.Enabled := false;
  DemoCanvas.TextOut(DemoTextPosition,0,DemoString);
  if DemoMode then
  begin
    dec(DemoTextPosition,3);
    if DemoTextPosition<-DemoTextWidth then
      DemoTextPosition := Panel1.Width
  end
  else
  begin
    if not RegistrationIntroShown then
    begin
      if DemoTextPosition>5 then
      begin
        IntroTimeOut := 0;
        dec(DemoTextPosition,6);
      end
      else
      begin
        inc(IntroTimeOut);
        if IntroTimeOut>35 then
        begin
          Panel1.Visible := false;
          DemoCanvas.Destroy;
{          UpdateDemoMode;}
          exit;
        end;
      end;
    end;
  end;
  DemoTimer.Enabled := true;
end;

procedure TPuzSolveForm.Panel1MouseDown(Sender: TObject;
  Button: TMouseButton; Shift: TShiftState; X, Y: Integer);
begin
  DemoTimer.Enabled := false;
  DemoStartX := DemoTextPosition-X;
  DemoMouseDown := true;
end;

procedure TPuzSolveForm.Panel1MouseMove(Sender: TObject;
  Shift: TShiftState; X, Y: Integer);
begin
  if DemoMouseDown then
  begin
    Panel1.Repaint;
    DemoTextPosition := DemoStartX+X;
    DemoTimerTimer(Self);
  end;
end;

procedure TPuzSolveForm.Panel1MouseUp(Sender: TObject;
  Button: TMouseButton; Shift: TShiftState; X, Y: Integer);
begin
  DemoTimer.Enabled := true;
  DemoMouseDown := false;
end;

procedure TPuzSolveForm.Z3DViewShowPanelDblClick(Sender: TObject);
var
  XQ,YQ : integer;
begin
  XQ := Last3DXPos div (Z3DView.ShowPanel.Width  div 3);
  YQ := Last3DYPos div (Z3DView.ShowPanel.Height div 3);
  if  (XQ =0) and
     ((YQ<>0) or (Last3DXPos<Last3DYPos)) then
    MnuViewEditClick(Self)
  else
    if YQ=0 then
      MnuToolbarClick(Self)
    else
      if (XQ>=2) or (YQ>=2) then
        MnuView3DControlClick(Self)
      else
        MnuFullScreenPopClick(Self);
end;

procedure TPuzSolveForm.MnuToolbarClick(Sender: TObject);
begin
  MnuToolBar.Checked := not MnuToolBar.Checked;
  ToolBarPanel.Visible := MnuToolBar.Checked;
end;

procedure TPuzSolveForm.MnuFullScreenPopClick(Sender: TObject);
begin
  MnuFullScreen.Checked := not MnuFullScreen.Checked;
  if MnuFullScreen.Checked then
  begin
    Z3DView.Puzz3DDraw.BorderWidth := 0;
    BorderStyle := bsNone;
    LastLeft    := Left;
    LastTop     := Top;
    LastWidth   := Width;
    LastHeight  := Height;
    Left :=0;
    Top  :=0;
    Width  := screen.Width;
    Height := screen.Height;
  {  MainMenu.Items.clear;}
  { MnuView.Parent := FullScreenPopUp;}
    MainMenu.Items.Remove(MnuFile);
    MainMenu.Items.Remove(MnuEdit);
    MainMenu.Items.Remove(MnuView);
    MainMenu.Items.Remove(MnuHelp);
    PopUpMenu.Items.Add(MnuFile);
    PopUpMenu.Items.Add(MnuEdit);
    PopUpMenu.Items.Add(MnuView);
    PopUpMenu.Items.Add(MnuHelp);
    StatusLine.Visible := false;
  end
  else
  begin
    Z3DView.Puzz3DDraw.BorderWidth := Z3DView.ShowPanel.BevelWidth;
    BorderStyle := bsSizeAble;
    Left   := LastLeft;
    Top    := LastTop;
    Width  := LastWidth;
    Height := LastHeight;
  {  MainMenu.Items.clear;}
  { MnuView.Parent := FullScreenPopUp;}
    PopUpMenu.Items.Remove(MnuFile);
    PopUpMenu.Items.Remove(MnuEdit);
    PopUpMenu.Items.Remove(MnuView);
    PopUpMenu.Items.Remove(MnuHelp);
    MainMenu.Items.Add(MnuFile );
    MainMenu.Items.Add(MnuEdit);
    MainMenu.Items.Add(MnuView);
    MainMenu.Items.Add(MnuHelp);
    StatusLine.Visible := true;
  end;
{  TButtFullScreen.Down  := MnuFullScreen.Checked;}
end;


procedure TPuzSolveForm.Z3DViewShowPanelMouseMove(Sender: TObject;
  Shift: TShiftState; X, Y: Integer);
begin
  Z3DView.FormMouseMove(Sender, Shift, X, Y);
  Last3DXPos := X;
  Last3DYPos := Y;
end;

procedure TPuzSolveForm.Z3DViewShowPanelMouseDown(Sender: TObject;
  Button: TMouseButton; Shift: TShiftState; X, Y: Integer);
begin
  Z3DView.FormMouseDown(Sender, Button, Shift, X, Y);
  Last3DXPos := X;
  Last3DYPos := Y;
end;

procedure TPuzSolveForm.MnuToolbarTextClick(Sender: TObject);
begin
  ToolBar.ShowCaptions := not ToolBar.ShowCaptions;
  AnimatePanel.Visible := ToolBar.ShowCaptions;
  ToolBarPanel.Height  := 33 + 13*byte(ToolBar.ShowCaptions);
  ToolBar.ButtonHeight := 26 + 13*byte(ToolBar.ShowCaptions);
  MnuToolbarText.Checked := ToolBar.ShowCaptions;
end;

procedure TPuzSolveForm.ToolBarDblClick(Sender: TObject);
begin
  MnuToolbarTextClick(Self);
end;

procedure TPuzSolveForm.Panel1Click(Sender: TObject);
begin
  if not DemoMode then
    Panel1.Visible := false;
end;

procedure TPuzSolveForm.FormCloseQuery(Sender: TObject; var CanClose: Boolean);
begin
  CanClose := CheckIfSaved;
end;

procedure TPuzSolveForm.DoShowMemo(const S : string);
begin
  Memo.Visible    := true;
  HideMemoButton.Visible := true;
  HideMemoButton.Caption := S;
  HideMemoButton.Left    := Memo.Left+Memo.Width-HideMemoButton.Width-20;
  HideMemoButton.Top     := Memo.Top+Memo.Height-HideMemoButton.Height-2;
end;

procedure TPuzSolveForm.Solutionoutput1Click(Sender: TObject);
begin
  Z3DView.Visible := false;
  Memo.Lines.Assign(ThePuzzle.PuzzleLog);
  zSolve.LinesToUpdate := Memo.Lines;
  DoShowMemo('Hide');
  Memo.ReadOnly   := true;
end;

procedure TPuzSolveForm.mnuEditInfoClick(Sender: TObject);
begin
  if Sender<>TButtInfo then
  begin
    mnuEditInfo.Checked := not mnuEditInfo.Checked;
    TButtInfo.Down := mnuEditInfo.Checked;
  end
  else
    mnuEditInfo.Checked := TButtInfo.Down;

  if mnuEditInfo.Checked then
  begin
    Z3DView.Visible := false;
    Memo.Lines.Assign(ThePuzzle.PuzzleInfo);
    zSolve.LinesToUpdate := nil;
    DoShowMemo('Store');
    Memo.ReadOnly   := false;
  end
  else
    HideMemoButtonClick(Self);
end;

procedure TPuzSolveForm.HideMemoButtonClick(Sender: TObject);
begin
  if HideMemoButton.Caption = 'Store' then
  begin
    ThePuzzle.PuzzleInfo.Assign(Memo.Lines);
    ThePuzzle.Modified := tmEdit;
  end;

  Memo.Visible    := false;
  zSolve.LinesToUpdate := nil;
  HideMemoButton.Visible := false;
  Z3DView.Visible := true;

  mnuEditInfo.Checked := false;
  TButtInfo.Down := false;
end;

procedure TPuzSolveForm.ZSolveButtStartZoekenClick(Sender: TObject);
begin
  ZSolve.ButtStartZoekenClick(Sender);

end;

procedure TPuzSolveForm.ZSolveUpdateVCLTimerTimer(Sender: TObject);
begin
  ZSolve.UpdateVCLTimerTimer(Sender);

end;

procedure TPuzSolveForm.Mnu640x480Click(Sender: TObject);
begin
  Width  := 640;
  Height := 480;
end;

procedure TPuzSolveForm.Mnu800x600Click(Sender: TObject);
begin
  Width  := 800;
  Height := 600;
end;

procedure TPuzSolveForm.Mnu1024x768Click(Sender: TObject);
begin
  Width  := 1024;
  Height := 768;
end;

{$WARNINGS OFF}
procedure TPuzSolveForm.Z3DViewScrollBar1Change(Sender: TObject);
begin
  Z3DView.ScrollBar1Change(Sender);

end;

procedure TPuzSolveForm.Z3DViewTextureButtonClick(Sender: TObject);
begin
  Z3DView.TextureButtonClick(Sender);

end;

end.

Done todo
  &New dissassembly
    &Factor 10-100 faster
    &Better piece disassembly choice
    -Piece disassembly choice based on position
      -Number of moves (based on all piece moves for this level)
      -Position of piece to move out
      -Weight of piece to move (larger piece last)
  &Sorting of disassemblies on difficulty in sollutions
  -Hang problem when there are more block in the pieces then in the result
  -Dawir baumeister same piece check bug

Moet nog
  -Analyze Tab in solve venster geeft soms access violation, geeft ook niet meer stukken weer.

  -Duidelijke help over welke button wat doet
  -Duidelijke meldingen over wat wel en niet kan
    -Disassembling als er nog geen assemblies zijn
      -Hint geven over eerst solve gebruiken of met assembling zelf eerst een assemblie te creeren.

  -Nieuwe disassembling afmaken
    -In play alle mogelijke moves weergeven leuk voor analyze en handig als debug
    -Recursief deze dingen door lopen steeds een recursie dieper aan de hand van opbouwende array
  -3D Orientatie venster met indicatie van move richting.
  -Play afmaken
    -Analyze moet dubbele stukken ook dubbel tonen
    -Standaard actie knop (Mousewheel en nog iets) voor roteren in assembling
    -Dragging richtingen in 3D moet locken aan blockpositie welke beetgepakt werd met rechtermuisknop
    -Disassembling moves opslaan in lijst waarschuwen dat bestaande moves overschreven worden mogelijkhijd tot kopieren van solve moves.
    -Assembling vreet resource door kleurtjes in dinges borland heeft blijkabaar een resource vreet habbit bij brushes

  -Solving
    -Gesloten Omtrek editable
    -Pieceplacements editable

  -OpenGL
    -Z buffer bug in 16bit oplossen
    -Instelling menu maken

  -3D view
    -Duidelijkere en minder irritante highlight voor geseletceerde stukken

  Interface

    &Repaint 3D view gaat soms fout

    -Help schrijven en aan kunnen roepen.
    &Er worden teveel Resources opgeslokt door het programma.

    -Full screen gaan doet veel te veel redraws.

  Solve engine
    -Use fixed position for solving crashed nu..

    -Disassembling bug bij 12 piece altekruis oplossen
    -Schuiven optimaliseren voor piston puzzle (belangrijk ook voor designer later)
    -Symetrie probleem beter oplossen.

  Instelbaar
    -Instellingen opslaan in de registry
    &Laatst bewerkte openen.
    &Laatste directorie onthouden.
    -Bewegingssnelheid van de animatie instelbaar maken
    -Preferences
      -Default Puzzels pad
      -Kleuren default

  Fixed
    &ShowInfo implementeren zodat je kan zien wat er gebeurt.
    &Probleem gefixed met rotaties die niet in oplossing passen werden verschillende stukjes als hetzelfde aangezien
    &Analyze kunnen afbreken
    &Geheugen opruimen bij afbreken

    &Fitting optimaliseren voor stacking puzzles
      &Stuk met minste mogelijkheden eerst in recursie
      &Na elke recursie beperken van andere stuk door scan
    &Resources van windows nog vrijgeven
    &Solve Options opslaan
    &Geheugen opruimen
    &Progress meter met estimated time meter
    &Stats opslaan
    &Pieceplacements opslaan
    &Solve Assemblie engine veel sneller
    &Solve info opslaan
    &Editor voor puzzle info
    &Showhint overal uitzetten
  02-6
    &Clear solutions automatisch doen als niet gestart
  01-6
    &Solve screen beter indelen
    &Piece placement tonen en kunnen editen
  31-5
    &Melding bij overschrijven (Naam anders dan  savenaam)
    &Repaint demopanel gaat soms fout
    &Highlight raster in 2D gaat niet altijd goed
    &Kleuren in solve moeten altijd kloppen!
    &Blijft hangen bij schuiven op de piston puzzel en soortgelijke puzzels Schuiven duurt gewoon lang
    &Kleuren gaan over de zijk na het verwijderen
    &Controle op lege lagen in de stukjes
    &Controle of stukje wel een geheel is.
  30-5
    &Puzzle filenaam zetten bij save
    &Positie van layer gaat mis als je minder layers selecteerd van 2 naar 1 in ieder geval editor
       gaat ervan over de zijk
    &debug knop eruit info op andere manier
    &Melding als de puzzel niet op te lossen is om de 1 of de andere reden.
    &Solve melding in engels onder View the zien
    &Solve process in 3D kunnen volgen
    &Solve niet kunnen starten als de puzzel fout is
    &Copy piece mag niet eerder werken dan dat er een stuk is om te kopieren
  29-5

    &Melding naar nederlands vertalen in solveengine
    &Dialogs voor opslaan van wijzigingen
    &Na zoeken oplossingen niet kunnen wijzigen tenzij je em als nieuwe puzzel opslaat of alle oplossingen weggooit.
    &Inlezen/Opslaan gaat soms fout
    &Oplossing op kunnen slaan
    &Moves comprimeren. Move 3x in dezelfde richting moet 1 keer zijn.
    &Opslitsen in
       In elkaar zetten/Uitelkaar halen

  28-5
    &Stukjes bewegen ook als je niet op solve staat en naar pieces of result gaat.
    &Solve verminkt kleuren van stukjes.
    &Soms bij het naar solve gaan crashed de boel?
    &Extentie meegeven bij het oplsaan.
    &Stuk blijft voorbij komen als er geen stukjes aanwezig zijn om te tonen.
    &3D- update soms niet
    &Kleine 3D venster maakt de boel traag als er niets is gesellecteerd
    &En maakt de boel stuk als tie niet visible is (Thread dus stoppen)
    &Solve moet niets tonen als er niets te tonen valt in 3D venster blijft nu laatst geselecteerde staan
    &Result kleur klopt niet bij het inlezen.
    &3D view houdt op met displayen by solve

    &Progress balk in StatusBar staat altijd op 0% iets mee doen of weghalen.
    &Statusbar goed inrichten of weglaten
    &Getallen bij rotatie delen door 10 voor het afdrukken
    &Laag nummering zien welke laag. (STaan nu streepjes voor)
    &Licentie verhaal regelen
    &Meerdere keren puzzels kunnen openen en new functie laten werken.
    &Install compileren (eitje)
    &Orientatie 3D en 2D goed overeen laten komen
    &Kleuren opslaan per puzzel en default kleuren in kunnen stellen (Er eerst helemaal uitgehaald)
    &Meer dan 1 laag in de 2D VIew
    &, Scheiding in de getallen bij aantal stukken geprobeerd.

Leuk
  Edit coordinaten in de status bar dus ook de layer
  Exporteren en importern van BOX en Genda van Bill Cuttler
  &Exploded view van de puzzel kunnen tonen

  Brush size.
  Multiple undo redo levels.
  Apparte undo redo knop
  Lagen copieren
  Copy paste voor stukje om van ene puzzel naar andere puzzel te kunnen moven
  Namen van Puzzel stukken zoals A1 A2 B C D. Deze namen terug laten komen in kleuren.
  Orientatie aanwijzing in hoek van 3D venster
  Viewpoints op kunnen slaan.
  Templates om van te kiezen bij new ( *.pzt)

Cosmetisch
  In Uitzoom icon
  Icon voor Toolbar aan uit in menu.
  Snelheid rotatie voorzien van -5....0....5 bv


New solve design met tabs

  Solver
    -Prescan pieces button
    -Piece placement
    -Detailed info for piece

    -Omtrek gesloten
    -Moeten we wel schuiven?
    -Start solving
    -Clear solutions

  Progress
    -Show in 3D
    -Solve speed
    -Pieces tried
    -Fitting or Shifting
    -Piece list met info per piece hoeveel we gehad hebben
      1  1/34
      2 12/23

  Solutions
    Solution info list 8-4-5 Schuivingen voordat stuk eruitgaat melden

    Solution progress

    3D/2D info onderin



   12345678
  1   //
  2   //
  3   //
  4 \\XX\\
  5 \\XX\\
  6 \\XX\\
  7   //
  8   //



  4 2
  4 2

   Hollow burr posabilities
    3^24*4^8 = 18,509,302,102,818,816

   Filled
    2^24*3^8 = 110,075,314,176








    8*8*8= 512

A.  360 blokjes met elkaar verg. = 60000 verg.

B.   360 blokjes plaatsen in array
    1536 array vergelijkingen 3*512
    1896 acties maar array geeftproblemen omdat de dimensies veranderen na schuiven

C.  Pointer arrays  192 = 3*64 Pointer arrays
    7560 acties 360 blokjes plaatsen in 3 pointer list arrays =3 *7 = 21 acties p zoeken,p kopie,p naar zelf,p verg met rest 4 acties gem



piece schuiven

  972 324*3 elementen
  array[XYZAs] array[PieceNr] array[PieceNr] bots na x blocks


Hieruit array bouwen met mogelijke posities na move 1

  array[1..



























