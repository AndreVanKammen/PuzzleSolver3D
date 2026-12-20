unit PuzzPlayFrame;

interface

uses
  PuzzDef,
  PuzzleSolutionsClass,
  PuzzSolverUnit,
  Puzz3DThread,
  Puzz3DViewFrame,
  PuzzEditFrame,
  AkColors,
  AKTypes,

  Windows, Messages, SysUtils, Classes, Graphics, Controls, Forms, Dialogs,
  StdCtrls, ComCtrls, ExtCtrls;

type
  TPuzzelPlayFrame = class(TFrame)
    PlayTab: TPageControl;
    TabAssembling: TTabSheet;
    TabDisassembling: TTabSheet;
    Panel3: TPanel;
    PuzzleAnalyzeList: TListView;
    Panel4: TPanel;
    AddToAssembliesBtn: TButton;
    GroupBox1: TGroupBox;
    AnalyzePiecePositionTrack: TTrackBar;
    Panel1: TPanel;
    GroupBox3: TGroupBox;
    SolveCurrentOpl: TTrackBar;
    Panel2: TPanel;
    MoveTree: TTreeView;
    Button3: TButton;
    Splitter1: TSplitter;
    Panel5: TPanel;
    InterlockingTree: TTreeView;
    Label1: TLabel;
    GetFromAssembliesBtn: TButton;
    procedure InterlockingTreeCustomDrawItem(Sender: TCustomTreeView;
      Node: TTreeNode; State: TCustomDrawState; var DefaultDraw: Boolean);
    procedure Update3DViewLinks(Puzz3DView: TPuzzel3DViewFrame);
    procedure UpdateVCL;
    procedure SolveCurrentOplChange(Sender: TObject);
    procedure SolveAnalyzeResult;
    procedure AnalyzePiecePositionTrackChange(Sender: TObject);
    procedure PuzzleAnalyzeListSelectItem(Sender: TObject; Item: TListItem;
      Selected: Boolean);
    procedure PuzzleAnalyzeListClick(Sender: TObject);
    procedure PuzzleAnalyzeListCustomDrawItem(Sender: TCustomListView;
      Item: TListItem; State: TCustomDrawState; var DefaultDraw: Boolean);
    procedure PlayTabChange(Sender: TObject);
    procedure Button3Click(Sender: TObject);
    procedure MoveTreeDblClick(Sender: TObject);
    procedure AddToAssembliesBtnClick(Sender: TObject);
    procedure GetFromAssembliesBtnClick(Sender: TObject);
    procedure PuzzleAnalyzeListChange(Sender: TObject; Item: TListItem;
      Change: TItemChange);
    procedure Panel3Enter(Sender: TObject);
    procedure Panel1Enter(Sender: TObject);
  private
    Preferred3DPos          : TInt3D;
    PreferredRot            : integer;
//    LastColumn1Width        : integer;
    CurrentMousePieceNr     : integer;
    Puzz3DDraw              : TPuzzel3DViewFrame;
    SpeelPos                : AlleStukjesPositiesType;
    SpeelPosNew             : AlleStukjesPositiesType;
    DragPieceNr             : integer;
    DragPieceStartX         : integer;
    DragPieceStartY         : integer;
    LastAngle               : integer;
//    PuzzleAnalyzeListRedraw : boolean;

    PieceAnalyzeObj         : TObject3DRecord;
    PieceAnalyzeShowObj     : TObject3DRecord;

    PiecePlaces             : TPiecePlacementList;
    PiecesInTheAssembly     : integer;
    CurrentAssembly         : TOplossingPos;
    CurrentPieceNr          : integer;
    PuzzleAnalyzeListChanging : boolean;

//    procedure MouseOverPieceAction(PieceNr: integer);
    procedure OnRightMouseDown(x, y: integer);
    procedure OnRightMouseDrag(x, y: integer);
    procedure OnRightMouseUp(x, y: integer);
    procedure SetMousePiecenr(PieceNr: integer);
    procedure SetResultInAnalyzeObj;
    procedure UpdateAnalyzeList;
    procedure UpdatePiecePlacements;
    { Private declarations }
  public
    { Public declarations }
    Editor        : TPuzzelEditFrame;
  end;

implementation

{$R *.DFM}

procedure TPuzzelPlayFrame.SetMousePiecenr(PieceNr : integer);
begin
(*  if SolvePageControl.ActivePage=SolutionTab then
  if SolveOplPiece.Visible then*)
  begin
    CurrentMousePieceNr := PieceNr;
{    SolveOplPiece.ItemIndex := PieceNr-1;
    SolveOplPieceClick(self);}
    if DragPieceNr = 0 then {We zijn niet aan het slepen}
    begin
//      fillchar(Puzz3DDraw.Puzz3DDraw.ShowSelected,SizeOf(Puzz3DDraw.Puzz3DDraw.ShowSelected),0);
//      Puzz3DDraw.Puzz3DDraw.ShowSelected[CurrentMousePieceNr] := true;
//      Puzz3DDraw.Puzz3DDraw.DoRedraw := 1;
    end;
  end;
end;
(*
procedure TPuzzelPlayFrame.MouseOverPieceAction(PieceNr: integer);
begin
{  SolveOplPiece.ItemIndex := PieceNr-1;}
end;
*)
procedure TPuzzelPlayFrame.OnRightMouseUp(x,y : integer);
begin
  DragPieceNr := 0;
  if PlayTab.ActivePage=TabDisassembling then
  begin
    Puzz3DDraw.Puzz3DDraw.LockPieceAndAngle := false;
  end;
  fillchar(Puzz3DDraw.Puzz3DDraw.ShowSelected,SizeOf(Puzz3DDraw.Puzz3DDraw.ShowSelected),0);
  Puzz3DDraw.Puzz3DDraw.ShowSelected[CurrentMousePieceNr] := true;
  Puzz3DDraw.Puzz3DDraw.DoRedraw := 1;
end;

procedure TPuzzelPlayFrame.OnRightMouseDown(x,y : integer);
var
  Item         : TListItem;
begin
  fillchar(Puzz3DDraw.Puzz3DDraw.ShowSelected,SizeOf(Puzz3DDraw.Puzz3DDraw.ShowSelected),0);
  Puzz3DDraw.Puzz3DDraw.ShowSelected[CurrentMousePieceNr] := true;
  DragPieceNr := CurrentMousePieceNr;

  if PlayTab.ActivePage<>TabDisassembling then
  begin
    if CurrentMousePieceNr<>0 then {!!!}
    begin
      Item := PuzzleAnalyzeList.FindCaption(0,IntToStr(DragPieceNr),false,true,false);
      if assigned(Item) then
        Item.Selected := true;

      Preferred3DPos := GetXYZFromDataPos(ThePuzzle.ResultObj.Max,PiecePlaces[DragPieceNr].PiecePlacementList.Placements[AnalyzePiecePositionTrack.Position].Offset);
      inc3D(Preferred3DPos,Preferred3DPos);
      inc3D(Preferred3DPos,ThePuzzle.PuzzleSolver.StukInfo[DragPieceNr].Rotations[PiecePlaces[DragPieceNr].PiecePlacementList.Placements[AnalyzePiecePositionTrack.Position].Rotation].Max);
      PreferredRot := PiecePlaces[DragPieceNr].PiecePlacementList.Placements[AnalyzePiecePositionTrack.Position].Rotation;
    end;
  end;

{  if PlayButton.Down then
  begin}
    DragPieceStartX := X;
    DragPieceStartY := Y;
    Puzz3DDraw.Puzz3DDraw.LockPieceAndAngle := true;
{  end
  else
  begin
    if CurrentMousePieceNr<>0 then
      if SolvePageControl.ActivePage=SolutionTab then
        if SolveOplPiece.Visible then
        begin
          SolveOplPiece.Checked[CurrentMousePieceNr-1] := not SolveOplPiece.Checked[CurrentMousePieceNr-1];
          SolveOplPieceClickCheck(Self);
        end;
  end;}
end;

procedure TPuzzelPlayFrame.OnRightMouseDrag(x,y : integer);
var
//  Tel2   : integer;
  Tel    : integer;
  MoveXY : TPoint;
  MoveCount : integer;
  Angle,Length : integer;
  AlreadyMoved : array[1..MaxStukjes] of integer;
  TreeRecurseCount : integer;
const
  InMouseDrag : boolean = false;

  procedure DoMovePiece(PieceNr,Length : integer);
  var
    PieceNr2 : integer;
    HitCount : integer;
  begin
    if AlreadyMoved[PieceNr]<Length then
    begin
      inc(MoveCount);
      AlreadyMoved[PieceNr] := Length;
      with ThePuzzle.PuzzleSolver do
        for PieceNr2 := 1 to PuzzleData.PieceCount do
        if PieceNr<>PieceNr2 then
        begin
          if Angle>0 then
            HitCount := DistanceArray[PieceNr2,PieceNr,Angle]
          else
            HitCount := DistanceArray[PieceNr,PieceNr2,Abs(Angle)];

          if HitCount<>-1 then
            if HitCount<Length then
              DoMovePiece(PieceNr2,Length-HitCount);
        end;
    end;
  end;

  procedure BuildDependancyTree(LastTreeNode : TTreeNode; PieceNr : integer);
  var
    PieceNr2    : integer;
    HitCount    : integer;
    NewTreeNode : TTreeNode;
  begin
    if TreeRecurseCount>=ThePuzzle.PieceCount then
      exit;

//    NewTreeNode := nil;
    Puzz3DDraw.Puzz3DDraw.ShowSelected[PieceNr] := true;
    with ThePuzzle.PuzzleSolver do
      for PieceNr2 := 1 to PuzzleData.PieceCount do
        if PieceNr<>PieceNr2 then
        begin
          if Angle>0 then
            HitCount := DistanceArray[PieceNr2,PieceNr,Angle]
          else
            HitCount := DistanceArray[PieceNr,PieceNr2,Abs(Angle)];

          if HitCount=0 then
            if TreeRecurseCount<3 then
              if LastTreeNode<>nil then
              begin
                NewTreeNode := InterlockingTree.Items.AddChild(LastTreeNode,IntToStr(PieceNr2));
                inc(TreeRecurseCount);
                BuildDependancyTree(NewTreeNode,PieceNr2);
                dec(TreeRecurseCount);
              end;
        end;
  end;

var
  SearchPos    : TInt3D;
  ScanIndex    : integer;
  SmallestDiff : integer;
  NewDiff      : integer;
  NewIndex     : integer;
  NewTreeNode  : TTreeNode;
  MakeMove     : boolean;
begin
  if InMouseDrag then
    exit;

  InMouseDrag := true;

  if PlayTab.ActivePage=TabDisassembling then
  begin
    if DragPieceNr<>0 then
    begin
      MoveCount := 0;
      fillchar(Puzz3DDraw.Puzz3DDraw.ShowSelected,SizeOf(Puzz3DDraw.Puzz3DDraw.ShowSelected),0);
      fillchar(AlreadyMoved,SizeOf(AlreadyMoved),0);
      MoveXY.X := DragPieceStartX-X;
      MoveXY.Y := DragPieceStartY-Y;
      SpeelPosNew := SpeelPos;
      MakeMove := Puzz3DDraw.Puzz3DDraw.GetMove(MoveXY,Angle,Length);
      with TPuzzleSolution(ThePuzzle.SolveSolutions[SolveCurrentOpl.Position-1]) do
      begin
        if OplPos[1].Rotation<>255 then
        begin
          ThePuzzle.PuzzleSolver.AddInfo('Voor move');
          ThePuzzle.PuzzleSolver.CreateDistanceArray(OplPos,SpeelPosNew);
          ThePuzzle.PuzzleSolver.AddInfo('Na move');
        end;

        if MakeMove then
          DoMovePiece(DragPieceNr,Length);

        if Angle<>LastAngle then
        begin
          InterlockingTree.Items.Clear;
          NewTreeNode := InterlockingTree.Items.AddChild(nil,IntToStr(DragPieceNr));
        end
        else
          NewTreeNode := nil;

        TreeRecurseCount := 1;
        if Angle<>0 then
          BuildDependancyTree(NewTreeNode,DragPieceNr);
      end;

      if MakeMove then
      begin
        if MoveCount<=((ThePuzzle.PieceCount+1) div 2) then
        begin
          DragPieceStartX := X;
          DragPieceStartY := Y;
          for tel := 1 to ThePuzzle.PieceCount do
            if AlreadyMoved[tel]<>0 then
              Puzz3DDraw.Puzz3DDraw.DoMove(SpeelPosNew[tel],Angle,AlreadyMoved[tel]);
        end;
        Puzz3DDraw.SetPos(SpeelPos,SpeelPosNew);
        SpeelPos := SpeelPosNew;
      end;

      if Angle<>LastAngle then
        if InterlockingTree.Items.Count >0 then
          InterlockingTree.Items[0].Expand(true);

      LastAngle := Angle;
    end;
  end
  else
  begin
    if DragPieceNr<>0 then {!!!}
    begin
      MoveXY.X := DragPieceStartX-X;
      MoveXY.Y := DragPieceStartY-Y;

      if Puzz3DDraw.Puzz3DDraw.GetMove(MoveXY,Angle,Length) then
      begin
        ScanIndex := AnalyzePiecePositionTrack.Position;
        Puzz3DDraw.Puzz3DDraw.DoMove(Preferred3DPos,Angle,Length);

        NewIndex := 1;
        SmallestDiff := 10000000;
        for Tel := 1 to AnalyzePiecePositionTrack.Max do
        begin
          inc(ScanIndex);
          if ScanIndex>AnalyzePiecePositionTrack.Max then
            ScanIndex := 1;
          with PiecePlaces[DragPieceNr].PiecePlacementList.Placements[ScanIndex] do
          begin
            SearchPos := GetXYZFromDataPos(ThePuzzle.ResultObj.Max,Offset);
            inc3D(SearchPos,SearchPos);
            inc3D(SearchPos,ThePuzzle.PuzzleSolver.StukInfo[DragPieceNr].Rotations[Rotation].Max);
            dec3D(SearchPos,Preferred3DPos);

            NewDiff := 2*(SearchPos.X*SearchPos.X+
                          SearchPos.Y*SearchPos.Y+
                          SearchPos.Z*SearchPos.Z)+
                       byte(Rotation<>PreferredRot);
          end;
          if NewDiff<SmallestDiff then
          begin
            SmallestDiff := NewDiff;
            NewIndex := ScanIndex;
          end;
        end;
        AnalyzePiecePositionTrack.Position := NewIndex;

        DragPieceStartX := X;
        DragPieceStartY := Y;
      end;
    end;
  end;
  InMouseDrag := false;
end;

type
  PTreeMoveInfo = ^TTreeMoveInfo;
  TTreeMoveInfo = record
    CurPos : AlleStukjesPositiesType;
  end;

const
  MaxMovesPerPiece = 10000;

procedure TPuzzelPlayFrame.Button3Click(Sender: TObject);
var
  PieceNr    : integer;
  Angle      : integer;
  MaxMoveLen : integer;
  MoveCount  : integer;
  MovePiece  : array[1..MaxStukjes] of boolean;
  MoveInfo   : PTreeMoveInfo;

  procedure DoMovePiece(PieceNr : integer);
  var
    PieceNr2 : integer;
    HitCount : integer;
  begin
    inc(MoveCount);
    MovePiece[PieceNr] := true;
    with ThePuzzle.PuzzleSolver do
      for PieceNr2 := 1 to PuzzleData.PieceCount do
        if not MovePiece[PieceNr2] then
        begin
          if Angle>0 then
            HitCount := DistanceArray[PieceNr2,PieceNr,Angle]
          else
            HitCount := DistanceArray[PieceNr,PieceNr2,Abs(Angle)];

          if HitCount=0 then
            DoMovePiece(PieceNr2)
          else
            if HitCount>0 then
              if HitCount<MaxMoveLen then
                MaxMoveLen := HitCount;
        end;
  end;

const
  AsStr     : array[1..3       ] of string[3] = ('Xas','Yas','Zas');
  NegPosStr : array[false..true] of string[3] = ('-->','<--');
var
  S   : string;
  Tel : integer;
  MoveCounter : integer;
  NewNode : TTreeNode;
begin
//  MoveTree.Items.Clear;
//  MoveTree.Selected.Data


  if MoveTree.Selected<>nil then
  begin
    SpeelPosNew := PTreeMoveInfo(MoveTree.Selected.Data).CurPos;
    Puzz3DDraw.SetPos(SpeelPos,SpeelPosNew);
    SpeelPos := SpeelPosNew;
    if MoveTree.Selected.HasChildren then
     exit;
  end
  else
    SpeelPosNew := SpeelPos;

  with TPuzzleSolution(ThePuzzle.SolveSolutions[SolveCurrentOpl.Position-1]) do
    ThePuzzle.PuzzleSolver.CreateDistanceArray(OplPos,SpeelPosNew);

  {Check current tree depth}
  for PieceNr := 1 to ThePuzzle.PuzzleSolver.PuzzleData.PieceCount do
    for Angle := -3 to 3 do
      if Angle<>0 then
      begin
        {Determine what to move}
        fillchar(MovePiece,SizeOf(MovePiece),false);
        {Determine the max length of this move}
        MaxMoveLen := 40;
        MoveCount := 0;
        DoMovePiece(PieceNr);
        if MoveCount<=((ThePuzzle.PieceCount+1) div 2) then
        begin
          S := IntToStr(PieceNr);
          for MoveCounter := 1 to MaxMoveLen do
          begin
            {Als ie eruit kan dan eruit}
            if MaxMoveLen=40 then
              if MoveCounter<40 then
                continue;

            SpeelPosNew := SpeelPos;
            for Tel := 1 to ThePuzzle.PieceCount do
              if MovePiece[Tel] then
              begin
                Puzz3DDraw.Puzz3DDraw.DoMove(SpeelPosNew[Tel],Angle,MoveCounter);
                if Tel<>PieceNr then
                  S := S+','+IntToStr(Tel);
              end;
              
//            if AddPosToPrevMoves(SpeelPosNew) then
            begin
              NewNode := MoveTree.Items.AddChild(MoveTree.Selected,S+NegPosStr[Angle>0]+AsStr[Abs(Angle)]+' '+IntToStr(MoveCounter));
              new(MoveInfo);
              MoveInfo.CurPos := SpeelPosNew;
              NewNode.Data    := MoveInfo;
            end;
          end;
        end;
        if MoveTree.Selected<>nil then
          MoveTree.Selected.Expand(true);

        {Determine if we didn't already did this move}
        {Optional: Determine if this move makes sence (Check if something changed in the movability)}
      end;
end;

procedure TPuzzelPlayFrame.MoveTreeDblClick(Sender: TObject);
begin
  SpeelPosNew := SpeelPos;
end;

procedure TPuzzelPlayFrame.Update3DViewLinks(Puzz3DView : TPuzzel3DViewFrame);
begin
  Puzz3DDraw := Puzz3DView;
  Puzz3DView.OnMouseOverPiece := SetMousePiecenr;
  Puzz3DView.OnRightMouseUp   := OnRightMouseUp  ;
  Puzz3DView.OnRightMouseDown := OnRightMouseDown;
  Puzz3DView.OnRightMouseDrag := OnRightMouseDrag;
end;

procedure TPuzzelPlayFrame.InterlockingTreeCustomDrawItem(Sender: TCustomTreeView;
  Node: TTreeNode; State: TCustomDrawState; var DefaultDraw: Boolean);
var
  NodeRect : TRect;
begin
  exit;
  //BORLAND BRUSH CACHE SUCKS!!!!!!!!!!!
  NodeRect := Node.DisplayRect(true);
  NodeRect.Right := InterlockingTree.width;
//  TreeView1.canvas.pen.Color   := ColorTable[StrToInt(Node.Text)];
  InterlockingTree.canvas.brush.Color := ColorTable[StrToInt(Node.Text)];
  InterlockingTree.canvas.rectangle(NodeRect);
  DefaultDraw := true;
end;

procedure TPuzzelPlayFrame.UpdateVCL;
begin
  SolveCurrentOpl.Enabled    := (ThePuzzle.SolveSolutions.Count>0);
  SolveCurrentOpl.Max        :=  ThePuzzle.SolveSolutions.Count;

  {Assembling}
  GetFromAssembliesBtn.Enabled      := ThePuzzle.SolveSolutions.Count>0;
  AnalyzePiecePositionTrack.Enabled := PuzzleAnalyzeList.SelCount>0;
end;

procedure TPuzzelPlayFrame.Panel1Enter(Sender: TObject);
begin
  if SolveCurrentOpl.Enabled then
    SolveCurrentOplChange(self);
end;

procedure TPuzzelPlayFrame.SolveCurrentOplChange(Sender: TObject);
begin
{$B-}
  if (ThePuzzle.SolveSolutions.Count<>0) then
  begin
{    SolveOplCountValue.Caption := IntToStr(SolveCurrentOpl.Position)+'/'+IntToStr(SolveCurrentOpl.Max);
    SolveOplPos.Max := TPuzzleSolution(ThePuzzle.SolveSolutions[SolveCurrentOpl.Position-1]).SolPos.OplCount;
    SolveOplPosChange(Sender);}
    Editor.EditRaster.SetObj(@TPuzzleSolution(ThePuzzle.SolveSolutions[SolveCurrentOpl.Position-1]).SolObj,0,false);
  end
  else
  begin
    Editor.EditRaster.SetObj(nil,0,false);
  end;
end;


procedure TPuzzelPlayFrame.SetResultInAnalyzeObj;
var
  Tel       : integer;
  ShowPiece : integer;
begin
  if (PieceAnalyzeObj.Max.X <> ThePuzzle.ResultObj.Max.X) or
     (PieceAnalyzeObj.Max.Y <> ThePuzzle.ResultObj.Max.Y) or
     (PieceAnalyzeObj.Max.Z <> ThePuzzle.ResultObj.Max.Z) then
  begin
    Editor.EditRaster.SetObj(nil,0,false);
    sleep(40);
    FreeObjData(PieceAnalyzeObj);
    FreeObjData(PieceAnalyzeShowObj);
  end;

  PieceAnalyzeObj.Max := ThePuzzle.ResultObj.Max;
  PieceAnalyzeShowObj.Max := ThePuzzle.ResultObj.Max;
  if PieceAnalyzeObj.Data=nil then
    GetObjData(PieceAnalyzeObj);
  if PieceAnalyzeShowObj.Data=nil then
    GetObjData(PieceAnalyzeShowObj);

  move(ThePuzzle.ResultObj.Data^,
       PieceAnalyzeObj.Data^,
       GetDataSize(PieceAnalyzeObj.Max));

  PiecesInTheAssembly := 0;
  Force3DObjectColor(PieceAnalyzeObj,HighlightGridIndex);
  for Tel := 0 to PuzzleAnalyzeList.Items.Count-1 do
    if PuzzleAnalyzeList.Items[Tel].Checked then
    begin
      inc(PiecesInTheAssembly);
      ShowPiece := StrToInt(PuzzleAnalyzeList.Items[Tel].Caption);
      with ThePuzzle.PuzzleSolver.StukInfo[ShowPiece] do
        if (CurrentAssembly[ShowPiece].Rotation <> 255) then
          Rotations[CurrentAssembly[ShowPiece].Rotation].
            PlaatsInOplossing(PieceAnalyzeObj,
                              CurrentAssembly[ShowPiece].Offset,
                              ShowPiece);
    end;

  move(PieceAnalyzeObj.Data^,
       PieceAnalyzeShowObj.Data^,
       GetDataSize(PieceAnalyzeObj.Max));
  Editor.EditRaster.SetObj(@PieceAnalyzeShowObj,0,false);
end;

procedure TPuzzelPlayFrame.UpdatePiecePlacements;
var
  RealPieceNr   : integer;
  PieceNr       : integer;
  Tel           : integer;
  OfsTel        : integer;
begin
  for RealPieceNr := 1 to ThePuzzle.PieceCount do
  begin
    PieceNr := ThePuzzle.PuzzleSolver.StukInfo[RealPieceNr].StukIndex;
    if assigned(ThePuzzle.PiecePlacements[PieceNr].PiecePlacementList) then
    begin
      SetResultInAnalyzeObj;
      for tel := 0 to GetDataSize(PieceAnalyzeObj.Max)-1 do
        if PieceAnalyzeObj.Data^[tel] in [HighlightGridIndex,RealPieceNr] then
          PieceAnalyzeObj.Data^[tel] := 0;

      if not assigned(PiecePlaces[RealPieceNr].PiecePlacementList) then
        new(PiecePlaces[RealPieceNr].PiecePlacementList); {!!}

      fillchar(PiecePlaces[RealPieceNr].PiecePlacementList^,SizeOf(PiecePlaces[RealPieceNr].PiecePlacementList^),0);

      for OfsTel := 0 to GetDataSize(PieceAnalyzeObj.Max)-1 do
      for tel := 1 to ThePuzzle.PiecePlacements[PieceNr].PiecePlacementList.PlacementCount do
        with ThePuzzle.PiecePlacements[PieceNr] do
          if (PiecePlacementList.Placements[Tel].Offset   =  OfsTel) then
          if (PiecePlacementList.Placements[Tel].Rotation <> 255) then
            if ThePuzzle.PuzzleSolver.StukInfo[PieceNr].Rotations[PiecePlacementList.Placements[Tel].Rotation].
                             PastInOplossing(PieceAnalyzeObj,
                                             PiecePlacementList.Placements[Tel].Offset) then
            begin
              inc(PiecePlaces[RealPieceNr].PiecePlacementList^.PlacementCount);
              PiecePlaces[RealPieceNr].PiecePlacementList.Placements[PiecePlaces[RealPieceNr].PiecePlacementList^.PlacementCount] :=
                         ThePuzzle.PiecePlacements[PieceNr].PiecePlacementList.Placements[Tel]
            end;

    end;
  end;

  for tel := 0 to GetDataSize(PieceAnalyzeObj.Max)-1 do
    if PieceAnalyzeObj.Data^[tel]=123 then
      PieceAnalyzeObj.Data^[tel] := HighlightGridIndex;

  UpdateAnalyzeList;
end;

procedure TPuzzelPlayFrame.UpdateAnalyzeList;
var
  Tel     : integer;
  PieceNr : integer;
begin
  PuzzleAnalyzeListChanging := true;
  for tel := 0 to PuzzleAnalyzeList.Items.Count-1 do
    with PuzzleAnalyzeList.Items[tel] do
    begin
      PieceNr := StrToInt(Caption);
      SubItems[1] := '?/'+IntToStr(PiecePlaces[PieceNr].PiecePlacementList.PlacementCount);
    end;
  PuzzleAnalyzeListChanging := false;
end;

procedure TPuzzelPlayFrame.SolveAnalyzeResult;
var
  PieceNr       : integer;
  NewItem       : TListItem;
//  AllBlockCount : integer;
//  AllPlaceCount : integer;
begin
  if not Assigned(Self) then
    exit;

  PuzzleAnalyzeListChanging := true;
  PuzzleAnalyzeList.Items.Clear;
//  AllBlockCount := 0;
//  AllPlaceCount := 0;
  SetResultInAnalyzeObj;
  UpdatePiecePlacements;

  for PieceNr := 1 to ThePuzzle.PieceCount do
  begin
    if assigned(PiecePlaces[PieceNr].PiecePlacementList) then
    begin
      NewItem := PuzzleAnalyzeList.Items.Add;
      NewItem.Caption := IntToStr(PieceNr);

      NewItem.SubItems.Add('Pos');
      NewItem.SubItems.Add('1/'+IntToStr(PiecePlaces[PieceNr].PiecePlacementList.PlacementCount));
//      inc(AllBlockCount,ThePuzzle.PuzzleSolver.StukInfo[PieceNr].BlockCount);
//      inc(AllPlaceCount,PiecePlaces[PieceNr].PiecePlacementList.PlacementCount);
    end;
  end;
  PuzzleAnalyzeListChanging := false;
end;

procedure TPuzzelPlayFrame.AnalyzePiecePositionTrackChange(Sender: TObject);
begin
  if assigned(PuzzleAnalyzeList.Selected) then
  begin
    PuzzleAnalyzeListChanging := true;
    PuzzleAnalyzeList.Selected.SubItems[1] := IntToStr(AnalyzePiecePositionTrack.Position)+'/'+
                                              IntToStr(AnalyzePiecePositionTrack.Max);
    PuzzleAnalyzeListChanging := false;
    with PiecePlaces[CurrentPieceNr] do
      CurrentAssembly[CurrentPieceNr] := PiecePlacementList.Placements[AnalyzePiecePositionTrack.Position];

    UpdatePiecePlacements;
    SetResultInAnalyzeObj;
  end;
end;

procedure TPuzzelPlayFrame.PuzzleAnalyzeListSelectItem(Sender: TObject;
  Item: TListItem; Selected: Boolean);
var
  Tel     : integer;
begin
  PuzzleAnalyzeListChanging := true;
  if Selected then
  begin
//    if not Item.Checked then
    begin
      UpdatePiecePlacements;

      CurrentPieceNr := StrToInt(Item.Caption);
      if PiecePlaces[CurrentPieceNr].PiecePlacementList.PlacementCount<>0 then
      begin
        Item.Checked := true;
        AnalyzePiecePositionTrack.Max := PiecePlaces[CurrentPieceNr].PiecePlacementList.PlacementCount;
    //    AnalyzePiecePositionTrack.Position := 1;
        for Tel := 1 to AnalyzePiecePositionTrack.Max do
          if (PiecePlaces[CurrentPieceNr].PiecePlacementList.Placements[tel].Offset  =CurrentAssembly[CurrentPieceNr].Offset  ) and
             (PiecePlaces[CurrentPieceNr].PiecePlacementList.Placements[tel].Rotation=CurrentAssembly[CurrentPieceNr].Rotation) then
            AnalyzePiecePositionTrack.Position := Tel;

        AnalyzePiecePositionTrackChange(Self);
      end
      else
      begin
        ShowMessage('There is no room in the puzzle left for this piece!');
//        Item.Selected := false;
        CurrentPieceNr := 0;
      end;
      UpdateVcl;
    end
  end
  else
    CurrentPieceNr := 0;
  PuzzleAnalyzeListChanging := false;
end;

procedure TPuzzelPlayFrame.AddToAssembliesBtnClick(Sender: TObject);
var
  Tel     : integer;
//  PieceNr : integer;
begin
  with ThePuzzle.PuzzleSolver do
  begin
    OplPos.OplCount := 0;
    SetResultInAnalyzeObj;

    for tel := 0 to PuzzleAnalyzeList.Items.Count-1 do
      if not PuzzleAnalyzeList.Items[tel].Checked then
        CurrentAssembly[StrToInt(PuzzleAnalyzeList.Items[Tel].Caption)].Rotation := 255;

    for tel := 0 to GetDataSize(PieceAnalyzeObj.Max)-1 do
      if PieceAnalyzeObj.Data^[tel] = HighlightGridIndex then
        PieceAnalyzeObj.Data^[tel] := 0;

    if ThePuzzle.SolveSolutions.CheckIfAlreadyInSolutions(PieceAnalyzeObj) then
      ShowMessage('This assembly is already in the sollutionlist!')
    else
    begin
      if (PiecesInTheAssembly < ThePuzzle.PieceCount) then
      begin
        if Application.MessageBox('This assembly isn''t complete! '+
                                  'Do you still want to add it?',
                                  'Warning',
                                  MB_YESNO                                  )=IDYES then
          ThePuzzle.SolveSolutions.Add(CurrentAssembly,
                                       PieceAnalyzeObj,
                                       OplPos)
      end
      else
        if CreateDisassembly(CurrentAssembly) then
        begin
          ThePuzzle.SolveSolutions.Add(CurrentAssembly,
                                       PieceAnalyzeObj,
                                       OplPos)
        end
        else
          if Application.MessageBox('This assembly can''t be disassembled! '+
                                    'Do you still want to add it?',
                                    'Warning',
                                    MB_YESNO                                  )=IDYES then
            ThePuzzle.SolveSolutions.Add(CurrentAssembly,
                                         PieceAnalyzeObj,
                                         OplPos);
    end;
  end;
  UpdateVCL;
end;

procedure TPuzzelPlayFrame.GetFromAssembliesBtnClick(Sender: TObject);
var
  Tel : integer;
begin
  CurrentAssembly := TPuzzleSolution(ThePuzzle.SolveSolutions[SolveCurrentOpl.Position-1]).OplPos;
  PuzzleAnalyzeListChanging := true;
  for tel := 0 to PuzzleAnalyzeList.Items.Count-1 do
    PuzzleAnalyzeList.Items[tel].Checked := CurrentAssembly[StrToInt(PuzzleAnalyzeList.Items[Tel].Caption)].Rotation<>255;
  PuzzleAnalyzeListChanging := false;
  SetResultInAnalyzeObj;
  UpdateVCL;
end;

procedure TPuzzelPlayFrame.PuzzleAnalyzeListClick(Sender: TObject);
begin
//  UpdatePiecePlacements;
end;

procedure TPuzzelPlayFrame.PuzzleAnalyzeListChange(Sender: TObject;
  Item: TListItem; Change: TItemChange);
begin
  if PuzzleAnalyzeListChanging then
    exit;
  if change=ctState then
  begin
    PuzzleAnalyzeListChanging := true;
    if (integer(Item.Data)<>0) <> Item.Checked then
    begin
      Item.Data := pointer(byte(Item.Checked));
      try
        StrToInt(Item.Caption);
        if Item.Checked then
        begin
          if not Item.Selected then
            Item.Selected := true
          else
            PuzzleAnalyzeListSelectItem(Self,Item,true)
        end
        else
          UpdatePiecePlacements;
      except
      end;
    end;
    PuzzleAnalyzeListChanging := false;
  end;
end;

procedure TPuzzelPlayFrame.Panel3Enter(Sender: TObject);
begin
  UpdatePiecePlacements;
end;

procedure TPuzzelPlayFrame.PuzzleAnalyzeListCustomDrawItem(
  Sender: TCustomListView; Item: TListItem; State: TCustomDrawState;
  var DefaultDraw: Boolean);
{var
  PuzzleAnalyzeList.Canvas.}
begin
//  PuzzleAnalyzeList.canvas.brush.Color := ColorTable[StrToInt(Item.Caption)];
{  PuzzleAnalyzeList.Canvas.Rectangle(ARect);}
end;

procedure TPuzzelPlayFrame.PlayTabChange(Sender: TObject);
begin
  if PlayTab.ActivePage=TabDisassembling then
    SolveCurrentOplChange(Self)
  else
    UpdatePiecePlacements;
end;




{
  Start
  |
  +--Move A
       Move A
       Move B

  + Move B

}
end.













