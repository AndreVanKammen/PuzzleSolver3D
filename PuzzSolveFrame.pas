unit PuzzSolveFrame;
{$DEFINE SMALLVIEW}

interface

uses
  PuzzDef,
  PuzzleSolutionsClass,
  PuzzSolverUnit,

  Windows, Messages, SysUtils, Classes, Graphics, Controls, Forms, Dialogs,
  StdCtrls, ComCtrls, Buttons, ExtCtrls, Puzz3DThread, Puzz3DViewFrame, PuzzEditFrame,
  AKTypes,
  AKColors, CheckLst;


type
  TPuzzelSolveFrame = class(TFrame)
    InEnUitElkaarTimer: TTimer;
    SolvePageControl: TPageControl;
    SolveTab: TTabSheet;
    SolutionTab: TTabSheet;
    Panel1: TPanel;
    AutoInEnUit: TSpeedButton;
    Label1: TLabel;
    Label2: TLabel;
    SolveOplCountValue: TLabel;
    SolveOplPos: TTrackBar;
    SolveCurrentOpl: TTrackBar;
    ShowPiecePanel: TPanel;
    SolveOplPiece: TCheckListBox;
    AnalyzePiecesTab: TTabSheet;
    Label5: TLabel;
    Panel2: TPanel;
    ClearSolutionsButton: TButton;
    ButtStartZoeken: TSpeedButton;
    Panel3: TPanel;
    GroupBox1: TGroupBox;
    AnlyzePiecePositionTrack: TTrackBar;
    PuzzleAnalyzeList: TListView;
    UpdateVCLTimer: TTimer;
    PageControl1: TPageControl;
    TabSheet1: TTabSheet;
    ProgressLabel: TLabel;
    SolveProgress: TProgressBar;
    Label4: TLabel;
    EstTimeLeft: TLabel;
    Label7: TLabel;
    Label3: TLabel;
    SolutionsLabel: TLabel;
    AssembliesLabel: TLabel;
    TabSheet2: TTabSheet;
    TrackAssemblingCheck: TCheckBox;
    SolveSpeed: TTrackBar;
    Label8: TLabel;
    Label9: TLabel;
    TrackDisassemblingCheck: TCheckBox;
    TabSheet3: TTabSheet;
    ChecksLabel: TLabel;
    BacktrackLabel: TLabel;
    PlacementsAssLabel: TLabel;
    Label10: TLabel;
    ElapsedTimeLabel: TLabel;
    GroupBox2: TGroupBox;
    DisassembleCheck: TCheckBox;
    OuterLimitsCheck: TCheckBox;
    PlacementLabel: TLabel;
    Label6: TLabel;
    StatusLabel: TLabel;
    Label11: TLabel;
    Label12: TLabel;
    Label13: TLabel;
    AllowDoubleSolutionsCheck: TCheckBox;
    SaveSolutionsCheck: TCheckBox;
    SolveInfoPanel: TPanel;
    Panel4: TPanel;
    AnalyzeButton: TButton;
    ExplodeButton: TSpeedButton;
    NextButton: TButton;
    ScanForPlacementCheck: TCheckBox;
    GroupBox3: TGroupBox;
    PriorityTrack: TTrackBar;
    Label14: TLabel;
    Label15: TLabel;
    SolutionInfoLabel: TLabel;
    Label16: TLabel;

    procedure ButtStartZoekenClick(Sender: TObject);
    procedure InEnUitElkaarTimerTimer(Sender: TObject);
    procedure SolveCurrentOplChange(Sender: TObject);
    procedure SolveOplPosChange(Sender: TObject);
    procedure SolveOplPieceClick(Sender: TObject);
    procedure SolveOplPieceDrawItem(Control: TWinControl; Index: Integer;
      Rect: TRect; pState: TOwnerDrawState);
    procedure SolveOplPieceClickCheck(Sender: TObject);
    procedure ClearSolutionsButtonClick(Sender: TObject);
    procedure TrackAssemblingCheckClick(Sender: TObject);
    procedure AnlyzePiecePositionTrackChange(Sender: TObject);
    procedure PuzzleAnalyzeListSelectItem(Sender: TObject; Item: TListItem;
      Selected: Boolean);
    procedure UpdateVCLTimerTimer(Sender: TObject);
    procedure SolvePageControlChange(Sender: TObject);
    procedure TrackDisassemblingCheckClick(Sender: TObject);
    procedure OuterLimitsCheckClick(Sender: TObject);
    procedure DisassembleCheckClick(Sender: TObject);
    procedure AllowDoubleSolutionsCheckClick(Sender: TObject);
    procedure SaveSolutionsCheckClick(Sender: TObject);
    procedure ExplodeButtonClick(Sender: TObject);
    procedure SolveSpeedChange(Sender: TObject);
    procedure NextButtonClick(Sender: TObject);
    procedure ScanForPlacementCheckClick(Sender: TObject);
    procedure PriorityTrackChange(Sender: TObject);

  private
    { Private declarations }
    CountDown        : boolean;
    NewSolPos        : integer;
    LastSolPos       : integer;
    PieceAnalyzeObj  : TObject3DRecord;
    CurrentPiece     : byte;
    CurrentMousePieceNr : integer;

    ExplodePos  : AlleStukjesPositiesType;
(*
    SpeelPos    : AlleStukjesPositiesType;
    SpeelPosNew : AlleStukjesPositiesType;
    DragPieceNr : integer;
    DragPieceStartX : integer;
    DragPieceStartY : integer;
*)
    OKToContinueFromStep : boolean;

    procedure SolveShowInfo;

    procedure UpdateStats(Force : boolean);
    function  TrimAllObjects : boolean;
    procedure OnRightMouseDown(x, y: integer);
    procedure OnRightMouseDrag(x, y: integer);
    procedure OnRightMouseUp(x, y: integer);
    procedure SetResultInAnalyzeObj;

  public
    { Public declarations }
    Puzz3DDraw    : TPuzzel3DViewFrame;
{$IFDEF SMALLVIEW}
    Piece3DDraw   : T3DPuzzelDraw;
{$ENDIF}
    Editor        : TPuzzelEditFrame;
    LinesToUpdate : TStrings;

    procedure SolveUpdateTracker;
    procedure SolveAnalyzeResult;
    procedure SolveStart;
    procedure SolveFinished;

    procedure ResetSolver;
    procedure UpdateVCL(SetPositions : boolean = true);
    procedure SetMousePiecenr(PieceNr: integer);
    procedure MouseOverPieceAction(PieceNr: integer);
    procedure Update3DViewLinks(Puzz3DView: TPuzzel3DViewFrame);
  end;

implementation

uses
  AKEDitRaster;

{$R *.DFM}
function TPuzzelSolveFrame.TrimAllObjects : boolean;
var
  FragCount : integer;
  Tel       : integer;
begin
  Result := false;
  for tel := 1 to ThePuzzle.PieceCount do
  begin
    if not Trim3DObject(ThePuzzle.PieceObj[tel]) then
    begin
      ShowMessage(Format('Piece %d is empty draw this piece or remove it!',[Tel]));
      exit;
    end;
    FragCount := Count3DObjectFragments(ThePuzzle.PieceObj[tel]);
    if FragCount>1 then
    begin
      ShowMessage(Format('Piece %d is divided in to %d fragments!',[Tel,FragCount]));
//      exit;
    end;
    Force3DObjectColor(ThePuzzle.PieceObj[tel],Tel);
  end;

  if not Trim3DObject(ThePuzzle.ResultObj) then
  begin
    ShowMessage('You must first draw the result before you can start solving!');
    exit;
  end;
  FragCount := Count3DObjectFragments(ThePuzzle.ResultObj);
  if FragCount>1 then
  begin
    ShowMessage(Format('The result is divided in to %d fragments!',[FragCount]));
//    exit;                                                                          -
  end;
  Force3DObjectColor(ThePuzzle.ResultObj,1);
  Result := true;
end;

procedure TPuzzelSolveFrame.SetMousePiecenr(PieceNr : integer);
begin
  if SolvePageControl.ActivePage=SolutionTab then
  if SolveOplPiece.Visible then
  begin
    CurrentMousePieceNr := PieceNr;
    SolveOplPiece.ItemIndex := PieceNr-1;
    SolveOplPieceClick(self);

    fillchar(Puzz3DDraw.Puzz3DDraw.ShowSelected,SizeOf(Puzz3DDraw.Puzz3DDraw.ShowSelected),0);
    Puzz3DDraw.Puzz3DDraw.ShowSelected[CurrentMousePieceNr] := true;
    Puzz3DDraw.Puzz3DDraw.DoRedraw := 1;
  end;
end;

procedure TPuzzelSolveFrame.MouseOverPieceAction(PieceNr: integer);
begin
{  SolveOplPiece.ItemIndex := PieceNr-1;}
end;

procedure TPuzzelSolveFrame.OnRightMouseUp(x,y : integer);
begin
{  fillchar(Puzz3DDraw.Puzz3DDraw.ShowSelected,SizeOf(Puzz3DDraw.Puzz3DDraw.ShowSelected),0);
  Puzz3DDraw.Puzz3DDraw.ShowSelected[CurrentMousePieceNr] := true;
  Puzz3DDraw.Puzz3DDraw.DoRedraw := 1;}
end;

procedure TPuzzelSolveFrame.OnRightMouseDown(x,y : integer);
begin
  fillchar(Puzz3DDraw.Puzz3DDraw.ShowSelected,SizeOf(Puzz3DDraw.Puzz3DDraw.ShowSelected),0);
  Puzz3DDraw.Puzz3DDraw.ShowSelected[CurrentMousePieceNr] := true;

  if CurrentMousePieceNr<>0 then
    if SolvePageControl.ActivePage=SolutionTab then
      if SolveOplPiece.Visible then
      begin
        SolveOplPiece.Checked[CurrentMousePieceNr-1] := not SolveOplPiece.Checked[CurrentMousePieceNr-1];
        SolveOplPieceClickCheck(Self);
      end;
end;

procedure TPuzzelSolveFrame.OnRightMouseDrag(x,y : integer);
begin
end;

procedure TPuzzelSolveFrame.Update3DViewLinks(Puzz3DView : TPuzzel3DViewFrame);
begin
  Puzz3DView.OnMouseOverPiece := SetMousePiecenr;
  Puzz3DView.OnRightMouseUp   := OnRightMouseUp  ;
  Puzz3DView.OnRightMouseDown := OnRightMouseDown;
  Puzz3DView.OnRightMouseDrag := OnRightMouseDrag;
end;

{Callback voor solver moet anders}
procedure TPuzzelSolveFrame.SolveUpdateTracker;
const
  LastOplCount : longint = 0;

  procedure DoWait;
  begin
    if SolveSpeed.Position>0 then
      sleep(SolveSpeed.Max-SolveSpeed.Position)
    else
    begin
      OKToContinueFromStep := false;
      NextButton.Enabled := true;
      while not OKToContinueFromStep do
        Application.ProcessMessages;
    end;
  end;

begin
  if visible and not ThePuzzle.PuzzleSolver.AbortSolver then
    if SolvePageControl.ActivePage=SolveTab then
    with ThePuzzle.PuzzleSolver do
    begin
      case SolveAction of
        saAnalyzing:;
        saAssembling:
        if TrackAssemblingCheck.Checked then
        begin
          CreateViewableAssemblie(false);
          Editor.EditRaster.SetObj(@ThePuzzle.PuzzleSolver.OplossingObj,0,false);
          Puzz3DDraw.SetPos(CurOplPos[Succ(CurOplCount)],CurOplPos[Succ(CurOplCount)]);
          DoWait;
        end;
        saDisassembling:
        if TrackDisassemblingCheck.Checked then
        begin
          CreateViewableAssemblie(false);
          Editor.EditRaster.SetObj(@ThePuzzle.PuzzleSolver.OplossingObj,0,false);
          Puzz3DDraw.SetPos(CurOplPos[Succ(CurOplCount)],CurOplPos[Succ(CurOplCount)]);
          DoWait;
        end;
      end;
    end;

  if Application.Terminated then
    ThePuzzle.PuzzleSolver.AbortSolver := true;
end;

procedure TPuzzelSolveFrame.SolveShowInfo;
begin
  SolveInfoPanel.Caption := ThePuzzle.PuzzleSolver.ShowInfoStr;
end;

procedure TPuzzelSolveFrame.SolveAnalyzeResult;
var
  NewItem       : TListItem;
  Tel           : integer;
  AllBlockCount : integer;
  AllPlaceCount : integer;
begin
  PuzzleAnalyzeList.Items.Clear;
  AllBlockCount := 0;
  AllPlaceCount := 0;
  for tel := 1 to ThePuzzle.PieceCount do
  if assigned(ThePuzzle.PiecePlacements[tel].PiecePlacementList) then
  begin
    NewItem := PuzzleAnalyzeList.Items.Add;
    NewItem.Caption := IntToStr(tel);

    NewItem.SubItems.Add(IntToStr(ThePuzzle.PuzzleSolver.StukInfo[tel].BlockCount));
    NewItem.SubItems.Add(IntToStr(ThePuzzle.PiecePlacements[tel].PiecePlacementList.PlacementCount));
    inc(AllBlockCount,ThePuzzle.PuzzleSolver.StukInfo[tel].BlockCount);
    inc(AllPlaceCount,ThePuzzle.PiecePlacements[tel].PiecePlacementList.PlacementCount);
  end;
  if AllBlockCount>0 then
  begin
    NewItem := PuzzleAnalyzeList.Items.Add;
    NewItem.Caption := 'All';
    NewItem.SubItems.Add(IntToStr(AllBlockCount));
    NewItem.SubItems.Add(IntToStr(AllPlaceCount));
  end;
end;

procedure TPuzzelSolveFrame.SolveStart;
begin
  UpdateVCL;
end;

procedure TPuzzelSolveFrame.SolveFinished;
begin
  ThePuzzle.PuzzleStats := ThePuzzle.PuzzleSolver.Stats;

  UpdateStats(true);
  if ThePuzzle.PuzzleSolver.SolveAction=saError then
  begin
    ThePuzzle.ClearSolutions(true);
    PuzzleAnalyzeList.Items.Clear;
  end;

  UpdateVCL;
end;

procedure TPuzzelSolveFrame.ButtStartZoekenClick(Sender: TObject);
begin
  PriorityTrack.Position := 3;
  if not TrimAllObjects then
    exit;

  if ThePuzzle.PieceCount<=1 then
  begin
    ShowMessage('You must enter more then one piece before you can solve something!');
    exit;
  end;

  if ThePuzzle.BusySolving then
  begin
    ThePuzzle.PuzzleSolver.AbortSolver := true;
    OKToContinueFromStep := true;
    exit;
  end;
(*
  if assigned(ThePuzzle.PuzzleSolver) then
    FreeAndNil(ThePuzzle.PuzzleSolver);
*)

  if not assigned(ThePuzzle.PuzzleSolver) then
    ThePuzzle.PuzzleSolver := TPuzzleSolver.Create;

  if (Sender<>AnalyzeButton) or not ThePuzzle.SolveAnalyzed then
    if ThePuzzle.Modified=tmNotModified then
      ThePuzzle.Modified := tmSolve;

  ThePuzzle.PuzzleSolver.TrackDisassembling := TrackDisassemblingCheck.Checked;
  ThePuzzle.PuzzleSolver.TrackAssembling    := TrackAssemblingCheck.Checked;
  ThePuzzle.PuzzleSolver.StartSolve(Sender=AnalyzeButton);

  UpdateVCL;
end;




procedure TPuzzelSolveFrame.InEnUitElkaarTimerTimer(Sender: TObject);
begin
  if not Visible then
    exit;

  if SolvePageControl.ActivePage<>SolutionTab then
    exit;

  if (Puzz3DDraw.Puzz3DDraw.StukDelta=0) then
  begin
    SolveOplPos.SelStart := 0;
    SolveOplPos.SelEnd   := 0;

    if AutoInEnUit.Down then
    if CountDown then
      SolveOplPos.Position := SolveOplPos.Position-1
    else
      SolveOplPos.Position := SolveOplPos.Position+1;
  end;

  if AutoInEnuit.Down then
  begin
    if SolveOplPos.Position = SolveOplPos.Max then
    begin
      InEnUitElkaarTimer.Interval := 1000;
      CountDown := true;
    end
    else
      if SolveOplPos.Position = SolveOplPos.Min then
      begin
        InEnUitElkaarTimer.Interval := 2000;
        CountDown := false;
      end
      else
        InEnUitElkaarTimer.Interval := 700;
  end;
end;

procedure TPuzzelSolveFrame.SolveCurrentOplChange(Sender: TObject);
begin
{$B-}
  if (ThePuzzle.SolveSolutions.Count<>0) then
  begin
    LastSolPos := 1;
    SolveOplCountValue.Caption := IntToStr(SolveCurrentOpl.Position)+'/'+IntToStr(SolveCurrentOpl.Max);
    SolveOplPos.Max := TPuzzleSolution(ThePuzzle.SolveSolutions[SolveCurrentOpl.Position-1]).SolPos.OplCount;
    SolutionInfoLabel.Caption := TPuzzleSolution(ThePuzzle.SolveSolutions[SolveCurrentOpl.Position-1]).GetOplInfoStr;
    SolveOplPosChange(Sender);
    Editor.EditRaster.SetObj(@TPuzzleSolution(ThePuzzle.SolveSolutions[SolveCurrentOpl.Position-1]).SolObj,0,false);
  end
  else
  begin
    SolveOplCountValue.Caption := '0';
    Editor.EditRaster.SetObj(nil,0,false);
  end;
end;

procedure TPuzzelSolveFrame.SolveOplPosChange(Sender: TObject);

  procedure SetNextPiece;
  type
    CC = array[1..SizeOf(TInt3D)] of char;
  var
    Tel      : integer;
    StTel    : integer;
    InPuzzel : array[1..MaxStukjes] of boolean;
    LastPos  : array[1..MaxStukjes] of TInt3D;
    NewPos   : TInt3D;
    InPuz    : boolean;
  begin
    with TPuzzleSolution(ThePuzzle.SolveSolutions[SolveCurrentOpl.Position-1]) do
    for tel := SolveOplPos.SelStart to SolveOplPos.SelEnd do
    begin
      for STTel := 1 to MaxStukjes do
      begin
        NewPos := SolPos.OplPos[Tel,STTel];
        InPuz := (abs(NewPos.X) < 30) and
                 (abs(NewPos.Y) < 30) and
                 (abs(NewPos.Z) < 30);

        if Tel <> SolveOplPos.SelStart then
          if CC(LastPos[StTel])<>CC(NewPos) then
          begin
            SolveOplPiece.ItemIndex := STTel-1;
            SolveOplPieceClick(Self);
            Puzz3DDraw.Puzz3DDraw.StukDeltaSlowOut := not InPuz and (LastSolPos<NewSolPos);
            exit;
          end;

        LastPos[StTel] := NewPos;
        InPuzzel[StTel] := InPuz;
      end;
    end;
  end;

begin
  if ThePuzzle.SolveSolutions.Count < SolveCurrentOpl.Position then
    exit;

  with TPuzzleSolution(ThePuzzle.SolveSolutions[SolveCurrentOpl.Position-1]) do
    if not assigned(SolPos.OplPos) then
      exit;

  NewSolPos := SolveOplPos.Position;

  if LastSolPos>NewSolPos then
  begin
    LastSolPos := NewSolPos+1;
    SolveOplPos.SelStart := NewSolPos;
    SolveOplPos.SelEnd   := LastSolPos;
  end
  else
  if LastSolPos<>NewSolPos then
  begin
    LastSolPos := NewSolPos-1;
    SolveOplPos.SelStart := LastSolPos;
    SolveOplPos.SelEnd   := NewSolPos;
  end;

  if LastSolPos <> NewSolPos then
  with TPuzzleSolution(ThePuzzle.SolveSolutions[SolveCurrentOpl.Position-1]) do
  begin
    SetNextPiece;
    if ThePuzzle.SolveSolutions.Count<>0 then
    begin
      Puzz3DDraw.SetPos(SolPos.OplPos[LastSolPos],
                        SolPos.OplPos[NewSolPos]);
      LastSolPos := NewSolPos;
    end;
  end;
end;

procedure TPuzzelSolveFrame.SolveOplPieceClick(Sender: TObject);
begin
{$IFDEF SMALLVIEW}
  if not Assigned(Piece3DDraw) then
  begin
    Piece3DDraw := T3DPuzzelDraw.Create(ShowPiecePanel);
    Piece3DDraw.BlokSize.Value := 110;
    Piece3DDraw.AutoZoom.Value := true;
    Piece3DDraw.AutoRotateX.Value := true;
    Piece3DDraw.AutoRotateY.Value := true;
    Piece3DDraw.AnimatedChanges.Value := false;
  end;

  if ThePuzzle.PieceCount>0 then
    if (SolveOplPiece.ItemIndex>=0) and (SolveOplPiece.ItemIndex<ThePuzzle.PieceCount) then
    begin
      if (SolveCurrentOpl.Position<=ThePuzzle.SolveSolutions.Count) and
         (TPuzzleSolution(ThePuzzle.SolveSolutions[SolveCurrentOpl.Position-1]).OplPos[1].Rotation<>255) then
      begin
        SetResultInAnalyzeObj;
        with ThePuzzle.PuzzleSolver.StukInfo[SolveOplPiece.ItemIndex+1] do
        with TPuzzleSolution(ThePuzzle.SolveSolutions[SolveCurrentOpl.Position-1]).OplPos[SolveOplPiece.ItemIndex+1] do
          Rotations[Rotation].PlaatsInOplossing(PieceAnalyzeObj,Offset,SolveOplPiece.ItemIndex+1);

        Piece3DDraw.SetTheNextObj(@PieceAnalyzeObj);
      end
      else
        Piece3DDraw.SetTheNextObj(@ThePuzzle.PieceObj[SolveOplPiece.ItemIndex+1])
    end
    else
      Piece3DDraw.SetTheNextObj(nil);

  Piece3DDraw.DoRedraw := 2;
{$ENDIF}
end;

procedure TPuzzelSolveFrame.UpdateStats(Force : boolean);
var
  Tel      : integer;
  Progress : integer;
  TempTS   : TTimeStamp;
begin
  if assigned(LinesToUpdate) then
  begin
    if LinesToUpdate.Count<ThePuzzle.PuzzleLog.Count then
      for tel := LinesToUpdate.Count to pred(ThePuzzle.PuzzleLog.Count) do
        LinesToUpdate.Add(ThePuzzle.PuzzleLog[tel]);
  end;
  if ThePuzzle.BusySolving or Force then
    SolveShowInfo;
  if ThePuzzle.BusySolving then
  begin
    ThePuzzle.PuzzleSolver.UpdateStats;
    case ThePuzzle.PuzzleSolver.SolveAction of
      saWaiting:       StatusLabel.Caption := 'waiting';
      saAnalyzing:     StatusLabel.Caption := 'analyzing';
      saAssembling:    StatusLabel.Caption := 'assembling';
      saDisassembling: StatusLabel.Caption := 'disassembling';
      saAborted:       StatusLabel.Caption := 'aborted';
      saFinished:      StatusLabel.Caption := 'finished';
      saError:         StatusLabel.Caption := 'error';
      else             StatusLabel.Caption := '';
    end;
  end
  else
    StatusLabel.Caption := 'nothing';

  AssembliesLabel.Caption    := Format('%.0n',     [ThePuzzle.PuzzleStats.OplossingenInElkaar *1.0]);
  SolutionsLabel.Caption     := Format('%.0n',     [ThePuzzle.PuzzleStats.OplossingenUitElkaar*1.0]);

  ChecksLabel.Caption        := Format('%.0n',[ThePuzzle.PuzzleStats.TotalPieceChecked*1.0]);
  PlacementLabel.Caption     := Format('%.0n',[ThePuzzle.PuzzleStats.TotalPieceFit    *1.0]);
  if ThePuzzle.PuzzleStats.OplossingenUitElkaar<>0 then
  begin
    BacktrackLabel.Caption     := Format('%.0n backtracks/solution'   ,[ThePuzzle.PuzzleStats.TotalPieceBackTrack/ThePuzzle.PuzzleStats.OplossingenUitElkaar]);
    PlacementsAssLabel.Caption := Format('%.0n placements/solution'   ,[ThePuzzle.PuzzleStats.TotalPieceFit      /ThePuzzle.PuzzleStats.OplossingenUitElkaar]);
  end;

  if ThePuzzle.SolveFinished then
    Progress := 100000
  else
    Progress := ThePuzzle.PuzzleStats.Progress;

  SolveProgress.Position   := Progress div 10;
  ProgressLabel.Caption    := Format('%.3n%%',[Progress / 1000]);

  try
    TempTS := MSecsToTimeStamp(ThePuzzle.PuzzleStats.MSecsLeft);
    EstTimeLeft.Caption      := IntToStr(TempTS.Date)+FormatDateTime('/hh:mm:ss',TimeStampToDateTime(TempTS));
    TempTS := MSecsToTimeStamp(ThePuzzle.PuzzleStats.MSecsEllapsed);
    ElapsedTimeLabel.Caption := IntToStr(TempTS.Date)+FormatDateTime('/hh:mm:ss',TimeStampToDateTime(TempTS));
  except
  end;
end;

procedure TPuzzelSolveFrame.UpdateVCL(SetPositions : boolean);
var
  Tel : byte;
begin
  if not Visible then
    exit;

       if ThePuzzle.BusySolving   then ButtStartZoeken.Caption := 'Interrupt solving'
  else if ThePuzzle.SolveFinished then ButtStartZoeken.Caption := 'Finished'
  else if ThePuzzle.SolveAnalyzed then ButtStartZoeken.Caption := 'Continue solving'
  else                                 ButtStartZoeken.Caption := 'Start solving';

  ScanForPlacementCheck.Checked     := ThePuzzle.Options.ScanForPlacement;
  OuterLimitsCheck.Checked          := ThePuzzle.Options.OmtrekGesloten;
  DisassembleCheck.Checked          := ThePuzzle.Options.Disassemble;
  SaveSolutionsCheck.Checked        := ThePuzzle.Options.SaveSolutions;
  AllowDoubleSolutionsCheck.Checked := ThePuzzle.Options.AllowDoubles;

  ScanForPlacementCheck.Enabled     := not ThePuzzle.SolveStart;
  OuterLimitsCheck.Enabled          := not ThePuzzle.SolveStart;
  DisassembleCheck.Enabled          := not ThePuzzle.SolveStart;
  SaveSolutionsCheck.Enabled        := not ThePuzzle.SolveStart;
  AllowDoubleSolutionsCheck.Enabled := not ThePuzzle.SolveStart and ThePuzzle.Options.SaveSolutions;
  PriorityTrack.Enabled             := ThePuzzle.BusySolving;

  ButtStartZoeken.Enabled      := not ThePuzzle.SolveFinished;
  ClearSolutionsButton.Enabled := ThePuzzle.SolveAnalyzed and not ThePuzzle.BusySolving;
  SolveCurrentOpl.Enabled      := (ThePuzzle.SolveSolutions.Count>0);
  SolveOplPos.Enabled          := (ThePuzzle.SolveSolutions.Count>0) and not(ExplodeButton.Down);
  if not SolveOplPos.Enabled then
    AutoInEnUit.Down := false;
  AutoInEnUit.Enabled          := SolveOplPos.Enabled;
  SolveCurrentOpl.Max          :=  ThePuzzle.SolveSolutions.Count;

  SolveSpeed.Enabled           := TrackAssemblingCheck.Checked or TrackDisassemblingCheck.Checked;
  AnalyzeButton.Enabled        := not ThePuzzle.SolveAnalyzed or not assigned(ThePuzzle.PuzzleSolver);
//  if ThePuzzle.SolveAnalyzed and not assigned(ThePuzzle.PuzzleSolver) then
//    ButtStartZoekenClick(AnalyzeButton);

  if SolvePageControl.ActivePage=SolutionTab then
  begin
    if ThePuzzle.SolveSolutions.Count>=SolveCurrentOpl.Position then
      with TPuzzleSolution(ThePuzzle.SolveSolutions[SolveCurrentOpl.Position-1]) do
        if SolPos.OplCount>=SolveOplPos.Position then
          Puzz3DDraw.SetPos(SolPos.OplPos[SolveOplPos.Position],
                            SolPos.OplPos[SolveOplPos.Position]);

    if SetPositions then
    begin
      SolveCurrentOplChange(Self);
      if ExplodeButton.Down then
        Puzz3DDraw.SetPos(ExplodePos,ExplodePos)
      else
        SolveOplPosChange(Self);
    end;

    SolveOplPiece.Items.Clear;
    for tel := 1 to ThePuzzle.PieceCount do
    begin
      SolveOplPiece.Items.Add(IntToStr(Tel));
      SolveOplPiece.Checked[Tel-1] := Puzz3DDraw.Puzz3DDraw.ST[Tel];
    end;
    SolveOplPieceClick(Self);

    if ThePuzzle.SolveSolutions.Count=0 then
      Editor.EditRaster.SetObj(nil,0,false);
  end
  else
  if SolvePageControl.ActivePage=AnalyzePiecesTab then
  begin
    Puzz3DDraw.Puzz3DDraw.ResetPositions;
    AnlyzePiecePositionTrackChange(Self);
  end
  else
  if SolvePageControl.ActivePage=AnalyzePiecesTab then
  begin
    Puzz3DDraw.Puzz3DDraw.ResetPositions;
    if assigned(ThePuzzle.PuzzleSolver) and ThePuzzle.BusySolving then
      Editor.EditRaster.SetObj(@ThePuzzle.PuzzleSolver.OplossingObj,0,false)
    else
      Editor.EditRaster.SetObj(nil,0,false)
  end
  else
    Editor.EditRaster.SetObj(nil,0,false);

  UpdateStats(false);
end;

procedure TPuzzelSolveFrame.SolveOplPieceDrawItem(Control: TWinControl;
  Index: Integer; Rect: TRect; pState: TOwnerDrawState);
begin
  with SolveOplPiece,Canvas do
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
      Font.Color  := ColorTable[Index+1];
      Pen.Color   := ColorTable[Index+1];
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

procedure TPuzzelSolveFrame.SolveOplPieceClickCheck(Sender: TObject);
begin
  with Puzz3DDraw.Puzz3DDraw do
  begin
    ST[SolveOplPiece.ItemIndex+1] := SolveOplPiece.Checked[SolveOplPiece.ItemIndex];
    DoRedraw := 2;
  end;
end;

procedure TPuzzelSolveFrame.ClearSolutionsButtonClick(Sender: TObject);
begin
  if not ThePuzzle.BusySolving then
  if Application.MessageBox('Are you sure you want to clear the solve progress and loose al the found solutions?','Confirm',MB_YESNO) = ID_YES then
  begin
    ThePuzzle.ClearSolutions;
    PuzzleAnalyzeList.Items.Clear;

    UpdateVCL;
    if ThePuzzle.Modified=tmSolve then
      ThePuzzle.Modified := tmNotModified;
  end;
end;

procedure TPuzzelSolveFrame.TrackAssemblingCheckClick(Sender: TObject);
begin
  LastSolPos := -1;
  UpdateVCL;
  ThePuzzle.PuzzleSolver.TrackAssembling    := TrackAssemblingCheck.Checked;
end;

procedure TPuzzelSolveFrame.TrackDisassemblingCheckClick(Sender: TObject);
begin
  LastSolPos := -1;
  UpdateVCL;
  ThePuzzle.PuzzleSolver.TrackDisassembling := TrackDisassemblingCheck.Checked;
end;

procedure TPuzzelSolveFrame.ResetSolver;
begin
  CurrentPiece := 0;
  PuzzleAnalyzeList.Items.Clear;
{$IFDEF SMALLVIEW}
  if Assigned(Piece3Ddraw) then
    Piece3Ddraw.SetTheNextObj(nil);
{$ENDIF}

  Editor.EditRaster.SetObj(nil,0,false);

  FreeAndNil(ThePuzzle.PuzzleSolver);
  FreeObjData(PieceAnalyzeObj);
end;

procedure TPuzzelSolveFrame.SetResultInAnalyzeObj;
begin
  if (PieceAnalyzeObj.Max.X <> ThePuzzle.ResultObj.Max.X) or
     (PieceAnalyzeObj.Max.Y <> ThePuzzle.ResultObj.Max.Y) or
     (PieceAnalyzeObj.Max.Z <> ThePuzzle.ResultObj.Max.Z) then
    FreeObjData(PieceAnalyzeObj);

  PieceAnalyzeObj.Max := ThePuzzle.ResultObj.Max;
  if PieceAnalyzeObj.Data=nil then
    GetObjData(PieceAnalyzeObj);

  move(ThePuzzle.ResultObj.Data^,
       PieceAnalyzeObj.Data^,
       GetDataSize(PieceAnalyzeObj.Max));

  Force3DObjectColor(PieceAnalyzeObj,HighlightGridIndex);
end;

procedure TPuzzelSolveFrame.AnlyzePiecePositionTrackChange(Sender: TObject);
var
  ShowPlacementNr : integer;
  ShowPiece       : integer;
begin
  if Assigned(ThePuzzle.PuzzleSolver) and (not(ThePuzzle.BusySolving) or ThePuzzle.SolveStart) then
  begin
    ShowPiece := CurrentPiece;
    if CurrentPiece=0 then
    begin
      if Assigned(AllPieceBits) then
      begin
        ShowPlacementNr := AllPieceBits^.PlacementInfo[AnlyzePiecePositionTrack.Position].PlaceNr;
        ShowPiece    := AllPieceBits^.PlacementInfo[AnlyzePiecePositionTrack.Position].FromPieceNr;
        ShowPiece    := ThePuzzle.PuzzleSolver.SortPieces[ShowPiece]^.Kleur;
      end
      else
        exit;
    end
    else
      ShowPlacementNr := AnlyzePiecePositionTrack.Position;


    SetResultInAnalyzeObj;

{    if Assigned(PuzzleSolver.OplRandOffsets) and (PuzzleSolver.OplRandBlokCount>0) then
      PuzzleSolver.PlaatsInOplossing(PuzzleSolver.OplRandOffsets,
                                     PuzzleSolver.OplRandBlokCount,
                                     PieceAnalyzeObj.Data,
                                     0,
                                     HighlightGridIndex);}

    with ThePuzzle.PuzzleSolver.StukInfo[ShowPiece],ThePuzzle.PiecePlacements[ShowPiece] do
      if (PiecePlacementList.Placements[ShowPlacementNr].Rotation <> 255) then
        Rotations[PiecePlacementList.Placements[ShowPlacementNr].Rotation].PlaatsInOplossing(
                                       PieceAnalyzeObj,
                                       PiecePlacementList.Placements[ShowPlacementNr].Offset,
                                       ShowPiece);

    Editor.EditRaster.SetObj(@PieceAnalyzeObj,0,false);
  end;
end;

procedure TPuzzelSolveFrame.PuzzleAnalyzeListSelectItem(Sender: TObject; Item: TListItem; Selected: Boolean);
begin
  if assigned(PuzzleAnalyzeList.Selected) then
  begin
    if PuzzleAnalyzeList.Selected.Caption='All' then
      CurrentPiece := 0
    else
      CurrentPiece := StrToInt(PuzzleAnalyzeList.Selected.Caption);

    if (CurrentPiece = 0) and assigned(AllPieceBits) then
      AnlyzePiecePositionTrack.Max := AllPieceBits.PlacementCount
    else
      AnlyzePiecePositionTrack.Max := ThePuzzle.PiecePlacements[CurrentPiece].PiecePlacementList.PlacementCount;

    AnlyzePiecePositionTrack.Position := 1;
    AnlyzePiecePositionTrackChange(Self);
  end;
end;

procedure TPuzzelSolveFrame.UpdateVCLTimerTimer(Sender: TObject);
const
  LastOplCount : longint = 0;
begin
  if Visible and ThePuzzle.BusySOlving then
  begin
    if (LastOplCount <> ThePuzzle.SolveSolutions.Count) then
    begin
      LastOplCount := ThePuzzle.SolveSolutions.Count;
      UpdateVCL;
    end;
    UpdateStats(false);
  end;
end;

procedure TPuzzelSolveFrame.SolvePageControlChange(Sender: TObject);
begin
  UPdateVCL;
end;


procedure TPuzzelSolveFrame.OuterLimitsCheckClick(Sender: TObject);
begin
  ThePuzzle.Options.OmtrekGesloten := OuterLimitsCheck.Checked;
end;

procedure TPuzzelSolveFrame.DisassembleCheckClick(Sender: TObject);
begin
  ThePuzzle.Options.Disassemble := DisassembleCheck.Checked;
end;

procedure TPuzzelSolveFrame.SaveSolutionsCheckClick(Sender: TObject);
begin
  if ThePuzzle.Options.SaveSolutions <> SaveSolutionsCheck.Checked then
  begin
    ThePuzzle.Options.SaveSolutions := SaveSolutionsCheck.Checked;
    UPdateVCL;
  end;
end;

procedure TPuzzelSolveFrame.AllowDoubleSolutionsCheckClick(Sender: TObject);
begin
  ThePuzzle.Options.AllowDoubles := AllowDoubleSolutionsCheck.Checked;
end;

procedure TPuzzelSolveFrame.ScanForPlacementCheckClick(Sender: TObject);
begin
  ThePuzzle.Options.ScanForPlacement := ScanForPlacementCheck.Checked;
end;

procedure TPuzzelSolveFrame.ExplodeButtonClick(Sender: TObject);
var
  tel : integer;
  I3D : TInt3D;
begin
  with TPuzzleSolution(ThePuzzle.SolveSolutions[SolveCurrentOpl.Position-1]) do
  begin
    if OplPos[1].Rotation<>255 then
    begin
      for tel := 1 to ThePuzzle.PieceCount do
      begin
        I3D := GetXYZFromDataPos(SolObj.Max,OplPos[Tel].Offset);
        I3D.X := I3D.X*2;
        I3D.Y := I3D.Y*2;
        I3D.Z := I3D.Z*2;
        with ThePuzzle.PuzzleSolver.StukInfo[Tel].Rotations[OplPos[Tel].Rotation] do
        begin
          inc(I3D.X,Max.X);
          inc(I3D.Y,Max.Y);
          inc(I3D.Z,Max.Z);
        end;
        dec(I3D.X,SolObj.Max.X);
        dec(I3D.Y,SolObj.Max.Y);
        dec(I3D.Z,SolObj.Max.Z);
        I3D.X := I3D.X*Thepuzzle.ResultObj.Max.X div 2;
        I3D.Y := I3D.Y*Thepuzzle.ResultObj.Max.Y div 2;
        I3D.Z := I3D.Z*Thepuzzle.ResultObj.Max.Z div 2;
        ExplodePos[tel] := I3D;
      end;
    end;
    UpdateVCL(false);
    if ExplodeButton.Down then
      Puzz3DDraw.SetPos(SolPos.OplPos[LastSolPos],ExplodePos)
    else
      Puzz3DDraw.SetPos(ExplodePos,SolPos.OplPos[LastSolPos]);
  end;
end;

procedure TPuzzelSolveFrame.SolveSpeedChange(Sender: TObject);
begin
  if SolveSpeed.Position = 0 then
  begin
    if not NextButton.Visible then
      SolveSpeed.Width := SolveSpeed.Width-34;
    NextButton.Visible := true;
  end
  else
  begin
    if NextButton.Visible then
      SolveSpeed.Width := SolveSpeed.Width+34;
    NextButton.Visible := false;
    OKToContinueFromStep := true;
  end;
end;

procedure TPuzzelSolveFrame.NextButtonClick(Sender: TObject);
begin
  OKToContinueFromStep := true;
  NextButton.Enabled := false;
end;

procedure TPuzzelSolveFrame.PriorityTrackChange(Sender: TObject);
begin
  if assigned(ThePuzzle) then
    if assigned(ThePuzzle.PuzzleSolver) then
      if ThePuzzle.BusySolving then
        ThePuzzle.PuzzleSolver.SetPriority(PriorityTrack.Position);
end;

{$WARNINGS OFF}
end.




{Before RecurseOut  1:23  0:13
12-30-99 18:09:36 ******************************Analyzing************************
12-30-99 18:09:36 Looking for symetry
12-30-99 18:09:36 Calculating the positions of every piece
12-30-99 18:09:36 Piece: 1  blocks:6   positions:264
12-30-99 18:09:36 Piece: 2  blocks:6   positions:264
12-30-99 18:09:36 Piece: 3  blocks:6   positions:160
12-30-99 18:09:36 Piece: 4  blocks:6   positions:264
12-30-99 18:09:36 Piece: 5  blocks:6   positions:160
12-30-99 18:09:36 Piece: 6  blocks:6   positions:264
12-30-99 18:09:36 Piece: 7  blocks:6   positions:160
12-30-99 18:09:36 Piece: 8  blocks:6   positions:160
12-30-99 18:09:36 Completly filled puzzle
12-30-99 18:09:36 231 positions of the first piece removed in connection with the symetry of the result
12-30-99 18:09:37 ******************************Start solving************************
12-30-99 18:10:58 Taken appart in 8 steps!
12-30-99 18:10:58 Solution 1 found
12-30-99 18:11:00 ***************Solutions found
12-30-99 18:11:00 Fitting: 1
12-30-99 18:11:00 Not locked: 1
12-30-99 18:11:00 After trying 8271649 pieces
12-30-99 18:11:00 ******************************Finished solving************************
12-30-99 18:18:50 ******************************Analyzing************************
12-30-99 18:18:50 Looking for symetry
12-30-99 18:18:50 Calculating the positions of every piece
12-30-99 18:18:50 Piece: 1  blocks:6   positions:160
12-30-99 18:18:50 Piece: 2  blocks:6   positions:160
12-30-99 18:18:50 Piece: 3  blocks:6   positions:160
12-30-99 18:18:50 Piece: 4  blocks:6   positions:160
12-30-99 18:18:50 Piece: 5  blocks:6   positions:264
12-30-99 18:18:50 Piece: 6  blocks:6   positions:264
12-30-99 18:18:50 Piece: 7  blocks:6   positions:264
12-30-99 18:18:50 Piece: 8  blocks:6   positions:264
12-30-99 18:18:50 Completly filled puzzle
12-30-99 18:18:50 140 positions of the first piece removed in connection with the symetry of the result
12-30-99 18:18:51 ******************************Start solving************************
12-30-99 18:18:53 Taken appart in 8 steps!
12-30-99 18:18:53 Solution 1 found
12-30-99 18:19:04 ***************Solutions found
12-30-99 18:19:04 Fitting: 1
12-30-99 18:19:04 Not locked: 1
12-30-99 18:19:04 After trying 1113028 pieces
12-30-99 18:19:04 ******************************Finished solving************************


After RecurseOut  1:00  0:10
12-30-99 18:07:01 ******************************Analyzing************************
12-30-99 18:07:01 Looking for symetry
12-30-99 18:07:01 Calculating the positions of every piece
12-30-99 18:07:01 Piece: 1  blocks:6   positions:264
12-30-99 18:07:01 Piece: 2  blocks:6   positions:264
12-30-99 18:07:01 Piece: 3  blocks:6   positions:160
12-30-99 18:07:01 Piece: 4  blocks:6   positions:264
12-30-99 18:07:01 Piece: 5  blocks:6   positions:160
12-30-99 18:07:01 Piece: 6  blocks:6   positions:264
12-30-99 18:07:01 Piece: 7  blocks:6   positions:160
12-30-99 18:07:01 Piece: 8  blocks:6   positions:160
12-30-99 18:07:01 Completly filled puzzle
12-30-99 18:07:01 231 positions of the first piece removed in connection with the symetry of the result
12-30-99 18:07:02 ******************************Start solving************************
12-30-99 18:08:01 Taken appart in 8 steps!
12-30-99 18:08:01 Solution 1 found
12-30-99 18:08:02 ***************Solutions found
12-30-99 18:08:02 Fitting: 1
12-30-99 18:08:02 Not locked: 1
12-30-99 18:08:02 After trying 616981 pieces
12-30-99 18:08:02 ******************************Finished solving************************
12-30-99 18:20:06 ******************************Analyzing************************
12-30-99 18:20:06 Looking for symetry
12-30-99 18:20:06 Calculating the positions of every piece
12-30-99 18:20:06 Piece: 1  blocks:6   positions:160
12-30-99 18:20:06 Piece: 2  blocks:6   positions:160
12-30-99 18:20:06 Piece: 3  blocks:6   positions:160
12-30-99 18:20:06 Piece: 4  blocks:6   positions:160
12-30-99 18:20:06 Piece: 5  blocks:6   positions:264
12-30-99 18:20:06 Piece: 6  blocks:6   positions:264
12-30-99 18:20:06 Piece: 7  blocks:6   positions:264
12-30-99 18:20:06 Piece: 8  blocks:6   positions:264
12-30-99 18:20:06 Completly filled puzzle
12-30-99 18:20:06 140 positions of the first piece removed in connection with the symetry of the result
12-30-99 18:20:07 ******************************Start solving************************
12-30-99 18:20:08 Taken appart in 8 steps!
12-30-99 18:20:08 Solution 1 found
12-30-99 18:20:17 ***************Solutions found
12-30-99 18:20:17 Fitting: 1
12-30-99 18:20:17 Not locked: 1
12-30-99 18:20:17 After trying 64026 pieces
12-30-99 18:20:17 ******************************Finished solving************************


12-30-99 19:41:42 ******************************Analyzing************************
12-30-99 19:41:42 Looking for symetry
12-30-99 19:41:42 Calculating the positions of every piece
12-30-99 19:41:42 Piece: 1  blocks:6   positions:264
12-30-99 19:41:42 Piece: 2  blocks:6   positions:264
12-30-99 19:41:42 Piece: 3  blocks:6   positions:160
12-30-99 19:41:42 Piece: 4  blocks:6   positions:264
12-30-99 19:41:42 Piece: 5  blocks:6   positions:160
12-30-99 19:41:42 Piece: 6  blocks:6   positions:264
12-30-99 19:41:42 Piece: 7  blocks:6   positions:160
12-30-99 19:41:42 Piece: 8  blocks:6   positions:160
12-30-99 19:41:42 Completly filled puzzle
12-30-99 19:41:42 231 positions of the first piece removed in connection with the symetry of the result
12-30-99 19:41:42 ******************************Start solving************************
12-30-99 19:42:00 Taken appart in 8 steps!
12-30-99 19:42:00 Solution 1 found
12-30-99 19:42:03 ***************Solutions found
12-30-99 19:42:03 Fitting: 1
12-30-99 19:42:03 Not locked: 1
12-30-99 19:42:03 After trying 151910 pieces
12-30-99 19:42:03 ******************************Finished solving************************


  PBlockOffset = ^TBlockOffset;
  TBlockOffset = packed record;
    X,Y,Z          : byte;
    PieceNr        : byte;
    NextXYSame     : PBlockOffset;
    NextYZSame     : PBlockOffset;
    NextXZSame     : PBlockOffset;
    NextPieceBlock
  end;

  XYSame : array[0..255,0..255] of PBlockOffset;
  YZSame : array[0..255,0..255] of PBlockOffset;
  XZSame : array[0..255,0..255] of PBlockOffset;
}
