unit AKEditRaster;

interface

uses
  Windows, Messages, SysUtils, Classes, Graphics, Controls, Forms, Dialogs,
  ExtCtrls,
  AKTypes,
  AKVarLink,
  AKColors;

const
  r2dInvalidRect = 255;
  r2dEmptyRect   = 0;
type
  TDrawOptions = (doHighlighted,doCheckered);
  TDrawOptionSet = set of TDrawOptions;
const
  DefaultSize : TInt3D = (X:6; Y:6; Z:6);

type
  TEditRaster = class(TCustomPanel)
  private
    { Private declarations }
    DrawColor : byte;
    UndoData   : TObject3DRecord;

    {Voor het raster}
    VeldMaat   : smallint;
    XOffset,
    YOffset    : smallint;

    {Om efficient om te gaan met de undo}
    ChangedSinceUndo : boolean;
    HoldMemoryResize : boolean;

    fOptions   : TDrawOptionSet;
    FOnUpdate: TNotifyEvent;
    FOnChange: TNotifyEvent;

    procedure DrawCell(X,Y : integer; pColor,pNextColor,pNextColor2 : byte; const Options : TDrawOptionSet);
    procedure RedrawRaster;

    procedure SetRaster(X,Y,Z : integer; Value : byte);
    function  GetRaster(X,Y,Z : integer) : byte;

    procedure SetCurrentXY(X, Y: integer);
    procedure SetOptions(const Value: TDrawOptionSet);
    function CheckCoordinates(X, Y, Z: integer): boolean;
    procedure DoSizeChange;
    procedure DoZChange;
    procedure SetOnUpdate(const Value: TNotifyEvent);
    procedure PosChanged;
    procedure UpdateSizeLinks;
    procedure SetOnChange(const Value: TNotifyEvent);
  protected
    { Protected declarations }
    procedure CMMouseLeave(var Message: TMessage); message CM_MOUSELEAVE;
    procedure Paint; override;
    procedure Resize; override;

    procedure MouseDown(Button: TMouseButton; Shift: TShiftState; X, Y: Integer); override;
    procedure MouseMove(Shift: TShiftState; X, Y: Integer); override;

  public
    { Public declarations }
    ObjData    : PObject3DRecord;
    MouseOverRaster : boolean;

    UndoAvail : TBooleanLinkVar;

    SymX    : TBooleanLinkVar;
    SymY    : TBooleanLinkVar;
    SymZ    : TBooleanLinkVar;

    StreamX : TBooleanLinkVar;
    StreamY : TBooleanLinkVar;
    StreamZ : TBooleanLinkVar;

    XPos    : TIntegerLinkVar;
    YPos    : TIntegerLinkVar;
    ZPos    : TIntegerLinkVar;

    XSize   : TIntegerLinkVar;
    YSize   : TIntegerLinkVar;
    ZSize   : TIntegerLinkVar;

    constructor Create(AOwner: TComponent); override;
    destructor Destroy; override;

    function  SetPosition(Check : boolean; X,Y,Z,B : byte) : boolean;
    procedure SetObj(P : pointer; Color : byte; Edit : boolean);

    procedure SaveForUndo;
    procedure DoUndo;

    property Raster[X,Y,Z : integer] : byte read GetRaster write SetRaster;

    procedure DoRotate(R : byte);
    procedure DoMove(pX, pY, pZ: SmallInt);
    procedure DoMirror(M: byte);
    procedure DoTrim;

  published
    { Published declarations }
    property Align;

    property Options : TDrawOptionSet read FOptions write SetOptions default [doHighlighted,doCheckered];
    property Color default clBlack;
    property Constraints;
    property Enabled;
    property TabOrder;
    property TabStop;
    property Visible;

    property OnCanResize;
    property OnClick;
    property OnConstrainedResize;
    property OnContextPopup;
    property OnDockDrop;
    property OnDockOver;
    property OnDblClick;
    property OnDragDrop;
    property OnDragOver;
    property OnEndDock;
    property OnEndDrag;
    property OnEnter;
    property OnExit;
    property OnGetSiteInfo;
    property OnMouseDown;
    property OnMouseMove;
    property OnMouseUp;
    property OnResize;
    property OnStartDock;
    property OnStartDrag;
    property OnUnDock;

    property OnUpdate : TNotifyEvent read FOnUpdate write SetOnUpdate;
    property OnChange : TNotifyEvent read FOnChange write SetOnChange;
  end;

procedure Register;


implementation

type
  Ch = array[1..SizeOf(TInt3D)] of char;

const
  DesignTimeData : array[1..13*5] of byte =
    (1,1,1,0,2,2,0,0,3,0,4,4,4,
     1,0,0,0,2,0,2,0,3,0,0,4,0,
     1,1,0,0,2,0,2,0,3,0,0,4,0,
     1,0,0,0,2,0,2,0,3,0,0,4,0,
     1,1,1,0,2,2,0,0,3,0,0,4,0);
  DesignTimeObj : TObject3DRecord = (Max:(X: 13; Y: 5; Z: 1); Data: @DesignTimeData);

constructor TEditRaster.Create(AOwner: TComponent);
begin
  inherited;

  UndoAvail := TBooleanLinkVar.Create;

  SymX    := TBooleanLinkVar.Create;
  SymY    := TBooleanLinkVar.Create;
  SymZ    := TBooleanLinkVar.Create;

  StreamX := TBooleanLinkVar.Create;
  StreamY := TBooleanLinkVar.Create;
  StreamZ := TBooleanLinkVar.Create;

  XPos    := TIntegerLinkVar.Create;
  YPos    := TIntegerLinkVar.Create;
  ZPos    := TIntegerLinkVar.Create;

  XSize   := TIntegerLinkVar.Create;
  YSize   := TIntegerLinkVar.Create;
  ZSize   := TIntegerLinkVar.Create;

  XPos.Value := 1;
  YPos.Value := 1;
  ZPos.Value := 1;

  ZPos.AddVarLink(TProcedureLink.Create(DoZChange));

  HoldMemoryResize := true;
  XSize.AddVarLink(TProcedureLink.Create(DoSizeChange));
  YSize.AddVarLink(TProcedureLink.Create(DoSizeChange));
  ZSize.AddVarLink(TProcedureLink.Create(DoSizeChange));
  HoldMemoryResize := false;

  XPos.AddVarLink(TProcedureLink.Create(PosChanged));
  YPos.AddVarLink(TProcedureLink.Create(PosChanged));

  DrawColor  := 1;

  if csDesigning in ComponentState then
    ObjData := @DesignTimeObj;

  Color   := clBlack;
  fOptions := [doHighlighted,doCheckered];
  ChangedSinceUndo := true;
end;


destructor TEditRaster.Destroy;
begin
  inherited;

  UndoAvail.Destroy;

  SymX.Destroy;
  SymY.Destroy;
  SymZ.Destroy;

  StreamX.Destroy;
  StreamY.Destroy;
  StreamZ.Destroy;

  XPos.Destroy;
  YPos.Destroy;
  ZPos.Destroy;

{  if ObjData.Data<>Nil then
    FreeMem(ObjData.Data,GetDataSize(ObjData.Max));}

  if (UndoData.Data<>Nil) then
    FreeObjData(UndoData);
end;

procedure TEditRaster.DrawCell(X,Y : integer; pColor,pNextColor,pNextColor2 : byte; const Options : TDrawOptionSet);
var
  Rect: TRect;
  PieceColor : longint;
begin
  with Rect do
  begin
    Left   := XOffset+(X-1)*VeldMaat;
    Top    := YOffset+(Y-1)*VeldMaat;
    Right  := XOffset+ X   *VeldMaat;
    Bottom := YOffset+ Y   *VeldMaat;
  end;
  with Canvas do
  begin
    if not Enabled then
      if pColor=r2dEmptyRect then
        pColor := r2dInvalidRect;

    case pColor of
      r2dInvalidRect:
      begin
        Brush.Color := Self.Color;
        Pen.Color   := Self.Color;
      end;
      r2dEmptyRect:
      begin
        Pen.Color   := clWhite;
        if pNextColor in [r2dInvalidRect,r2dEmptyRect] then
        begin
          if pNextColor2 in [r2dInvalidRect,r2dEmptyRect] then
          begin
(*
            if pColor=r2dInvalidRect then
            begin
              Brush.Color := Self.Color;
              Pen.Color   := Self.Color;
            end
            else
*)
            Brush.Color := Self.Color
          end
          else
            Brush.Color := ChangeColor(ColorTable[pNextColor2],10);
        end
        else
          Brush.Color := ChangeColor(ColorTable[pNextColor],5);
      end;
      else
      begin
        if doCheckered in Options then
        begin
          if ((ZPos.Value+X+Y) and 1)=1 then
            PieceColor := ChangeColor(ColorTable[pColor],1)
          else
            PieceColor := ColorTable[pColor];

          Brush.Color := PieceColor;
          Pen.Color   := PieceColor;
        end
        else
        begin
          Brush.Color := ColorTable[pColor];
          Pen.Color   := ColorTable[pColor];
        end;
      end;
    end;

    Rectangle(Rect.Left,Rect.Top,Rect.Right,Rect.Bottom);
    if doHighLighted in Options then
    begin
      Brush.Color := ChangeColor(not Brush.Color and $FFFFFF,3);
      Brush.Style := bsDiagCross;
      Pen.Color   := not Pen.Color   and $FFFFFF;
      Rectangle(Rect.Left,Rect.Top,Rect.Right,Rect.Bottom);
      Brush.Style := bsSolid;
    end;
  end;
end;

function TEditRaster.SetPosition(Check : boolean; X,Y,Z,B : byte) : boolean;

  procedure SP(Z,X,Y,B : byte);
  var
    XS,YS,ZS : boolean;
    XP,YP,ZP : byte;
  begin
    for XS := false to SymX.Value do
    begin
      if XS then
        XP := succ(ObjData.Max.X-X)
      else
        XP := X;

      for YS := false to SymY.Value do
      begin
        if YS then
          YP := succ(ObjData.Max.Y-Y)
        else
          YP := Y;

        for ZS := false to SymZ.Value do
        begin
          if ZS then
            ZP := succ(ObjData.Max.Z-Z)
          else
            ZP := Z;

          if Check then
          begin
            if MouseOverRaster then
              if (XP=XPos.Value) and
                 (YP=YPos.Value) and
                 (ZP=ZPos.Value) then
                SetPosition := true;
          end
          else
            Raster[XP,YP,ZP] := B;
        end;
      end;
    end;
  end;

var
  P : byte;
begin
  SetPosition := false;
  if ObjData=Nil then
    exit;

  if StreamX.Value then for P := 1 to ObjData.Max.X do SP(Z,P,Y,B);
  if StreamY.Value then for P := 1 to ObjData.Max.Y do SP(Z,X,P,B);
  if StreamZ.Value then for P := 1 to ObjData.Max.Z do SP(P,X,Y,B);
  SP(Z,X,Y,B);
end;

procedure TEditRaster.PosChanged;
begin
  if (doHighlighted in FOptions) and MouseOverRaster then
    Invalidate;
end;

procedure TEditRaster.SetCurrentXY(X,Y : integer);
var
  MOut : boolean;
begin
  if (ObjData=Nil) or (VeldMaat=0) then
    exit;

  MOut := (X<XOffset) or (X>(XOffset+ObjData.Max.X*VeldMaat)) or
          (Y<YOffset) or (Y>(YOffset+ObjData.Max.Y*VeldMaat));
  if MOut then
  begin
    XPos.Value := 0;
    YPos.Value := 0;
  end
  else
  begin
    XPos.Value := (X-XOffset) div veldmaat+1;
    YPos.Value := (Y-YOffset) div veldmaat+1;
  end;

  if MouseOverRaster <> not MOut then
  begin
    MouseOverRaster := not MOut;
    if Assigned(FOnUpdate) then
      FOnUpdate(Self);
    PosChanged;  
  end;
end;

procedure TEditRaster.MouseDown(Button: TMouseButton; Shift: TShiftState; X, Y: Integer);
var
  B : byte;
begin
  inherited;

  SaveForUndo;

  if (Button = mbLeft) then
    B := DrawColor
  else
    if (Button = mbRight) then
      B := 0
    else
      exit;

  SetCurrentXY(X,Y);
  SetPosition(false,XPos.Value,YPos.Value,ZPos.Value,B);
end;

procedure TEditRaster.MouseMove(Shift: TShiftState; X, Y: Integer);
var
  B : byte;
begin
  inherited;
  SetCurrentXY(X,Y);

  if (ssLeft in Shift) then
  begin
    B := DrawColor;
    SetPosition(false,XPos.Value,YPos.Value,ZPos.Value,B);
  end;
  if (ssRight in Shift) then
  begin
    B := 0;
    SetPosition(false,XPos.Value,YPos.Value,ZPos.Value,B);
  end;
end;

procedure TEditRaster.Paint;
begin
{  inherited;}
  RedrawRaster;
  if Assigned(FOnUpdate) then
    FOnUpdate(Self);
end;

procedure TEditRaster.Resize;
begin
  inherited;
  invalidate;

{  RedrawRaster;}
end;

procedure TEditRaster.UpdateSizeLinks;
begin
  HoldMemoryResize := true;
  XSize.Value := ObjData.Max.X;
  YSize.Value := ObjData.Max.Y;
  ZSize.Value := ObjData.Max.Z;
  HoldMemoryResize := false;
end;

procedure TEditRaster.SetObj(P : pointer; Color : byte; Edit : boolean);
begin
  Enabled := Edit or (P=nil);

  UndoAvail.Value := false;
  ObjData   := P;
  DrawColor := Color;
  Enabled   := Edit;
  if ObjData=Nil then
    exit;

  if (ObjData.Max.X<=0) or
     (ObjData.Max.Y<=0) or
     (ObjData.Max.Z<=0) then
    ObjData.Max := DefaultSize;

  UpdateSizeLinks;

  if ObjData.Data=Nil then
    GetObjData(ObjData^)
  else
    if (Color<>0) and Edit then
      Force3DObjectColor(ObjData^,Color);

  Invalidate;
  if Assigned(FOnUpdate) then
    FOnUpdate(Self);
end;

procedure TEditRaster.RedrawRaster;
var
  X,Y  : integer;
  BordMaat : smallint;
  Opt  : TDrawOptionSet;
begin
  if ObjData=Nil then
  begin
    Canvas.brush.Color := clBlack;
    Canvas.brush.Style := bsSolid;
    Canvas.pen.Color := clBlack;
    Canvas.Rectangle(0,0,Width,Height);
    exit;
  end;

  BordMaat := ClientWidth div ObjData.Max.X;
  if (ClientHeight div ObjData.Max.Y)<BordMaat then
    VeldMaat := ClientHeight div ObjData.Max.Y
  else
    VeldMaat := BordMaat;

  Canvas.Pen.Style := psSolid;
  Canvas.Pen.Color := clWhite;
  YOffset := (ClientHeight-(VeldMaat*ObjData.Max.Y)) div 2;
  XOffset := (ClientWidth-(VeldMaat*ObjData.Max.X)) div 2;
  for X := 1 to ObjData.Max.X do
    for Y := 1 to ObjData.Max.Y do
    begin
      if not SetPosition(true,X,Y,ZPos.Value,0) then
        Opt := FOptions-[doHighlighted]
      else
        Opt := FOptions;
      DrawCell(X,Y,Raster[X,Y,ZPos.Value],
                   Raster[X,Y,ZPos.Value+1],
                   Raster[X,Y,ZPos.Value+2],Opt);
    end;

  Canvas.Brush.Color := Self.Color;
  Canvas.Pen.Color   := Self.Color;
{  if XOffset<>0 then}
  begin
    Canvas.Rectangle(0,0,XOffset,ClientHeight);
    Canvas.Rectangle(XOffset+ObjData.Max.X*VeldMaat,0,ClientWidth,ClientHeight);
  end;
{  if YOffset<>0 then}
  begin
    Canvas.Rectangle(0,0,ClientWidth,YOffset);
    Canvas.Rectangle(0,YOffset+ObjData.Max.Y*VeldMaat,ClientWidth,ClientHeight);
  end;
end;

procedure TEditRaster.CMMouseLeave(var Message: TMessage);
begin
  inherited;
  MouseOverRaster := false;
  Invalidate;
  if Assigned(FOnUpdate) then
    FOnUpdate(Self);
end;

procedure TEditRaster.SaveForUndo;
begin
  if not ChangedSinceUndo then
    exit;
  if ObjData=Nil then
    exit;

  UndoAvail.Value := true;
  if (UndoData.Data=Nil) or (ch(ObjData.Max)<>ch(UndoData.Max)) then
  begin
    if (UndoData.Data<>Nil) then
      FreeObjData(UndoData);
    UndoData.Max := ObjData.Max;
    GetObjData(UndoData);
  end;
  move(ObjData.Data^,UndoData.Data^,GetDataSize(UndoData.Max));
  ChangedSinceUndo := false;
end;

procedure TEditRaster.DoUndo;
var
  TMPData : TObject3DRecord;
begin
  if UndoData.Data<>Nil then
  begin
    {Tmpdata maken en vullen met Undo Data}
    TMPData.Max := UndoData.Max;
    GetObjData(TMPData);
    move(UndoData.Data^,TMPData.Data^,GetDataSize(UndoData.Max));

    {Undo buffer eventueel resizen}
    if Ch(UndoData.Max)<>ch(ObjData.Max) then
    begin
      FreeObjData(UndoData);
      UndoData.Max := ObjData.Max;
      GetObjData(UndoData);
    end;

    {Undo buffer vullen met ObjData}
    move(ObjData.Data^,UndoData.Data^,GetDataSize(UndoData.Max));

    {Obj data eventueel resizen}
    if Ch(TMPData.Max)<>ch(ObjData.Max) then
    begin
      FreeObjData(ObjData^);
      ObjData.Max := TMPData.Max;
      GetObjData(ObjData^);
      UpdateSizeLinks;
    end;

    {Tmp(UnDO) buffer moven naar objdata}
    move(TMPData.Data^,ObjData.Data^,GetDataSize(ObjData.Max));

    {Memory weer opruimen}
    FreeObjData(TMPData);
    ChangedSinceUndo := true;
  end;
  Invalidate;
  if Assigned(FOnUpdate) then
    FOnUpdate(Self);
end;

procedure TEditRaster.SetOptions(const Value: TDrawOptionSet);
begin
  FOptions := Value;
  Invalidate;
  if Assigned(FOnUpdate) then
    FOnUpdate(Self);
end;


function TEditRaster.CheckCoordinates(X,Y,Z : integer) : boolean;
begin
  if ObjData=Nil then
    Result := false
  else
    if (X<=0) or (X>ObjData.Max.X) or
       (Y<=0) or (Y>ObjData.Max.Y) or
       (Z<=0) or (Z>ObjData.Max.Z) then
      Result := false
    else
      Result := true;
end;

function TEditRaster.GetRaster(X, Y, Z: integer): byte;
var
  P : TInt3D;
begin
  if not CheckCoordinates(X,Y,Z) then
    Result := r2dInvalidRect
  else
  begin
    P.X := X-1;
    P.Y := Y-1;
    P.Z := Z-1;
    if ObjData=nil then
      Result := r2dInvalidRect
    else
      Result := ObjData.Data[GetDataPos(ObjData.Max,P)];
  end;
end;

procedure TEditRaster.SetRaster(X, Y, Z : integer; Value: byte);
var
  P : TInt3D;
begin
  if CheckCoordinates(X,Y,Z) then
  begin
    P.X := X-1;
    P.Y := Y-1;
    P.Z := Z-1;
    if ObjData<>nil then
    if ObjData.Data[GetDataPos(ObjData.Max,P)] <> Value then
    begin
      ObjData.Data[GetDataPos(ObjData.Max,P)] := Value;
      ChangedSinceUndo := true;

      if Assigned(FOnChange) then
        FOnChange(Self);

      if Assigned(FOnUpdate) then
        FOnUpdate(Self);
      Invalidate;
    end;
  end;
end;

procedure TEditRaster.DoZChange;
begin
  Invalidate;
  if Assigned(FOnUpdate) then
    FOnUpdate(Self);
end;

procedure TEditRaster.SetOnUpdate(const Value: TNotifyEvent);
begin
  FOnUpdate := Value;
end;

procedure TEditRaster.DoMirror(M : byte);
begin
  if (ObjData=nil) then
    exit;
  SaveForUndo;
  Transform3DObject(ObjData^,taMirror,M,0,0,0);
  Invalidate;
  if Assigned(FOnUpdate) then
    FOnUpdate(Self);
end;

procedure TEditRaster.DoMove(pX,pY,pZ : SmallInt);
begin
  if (ObjData=nil) then
    exit;
  SaveForUndo;
  Transform3DObject(ObjData^,taMove,0,pX,pY,pZ);
  Invalidate;
  if Assigned(FOnUpdate) then
    FOnUpdate(Self);
end;

procedure TEditRaster.DoRotate(R: byte);
begin
  if (ObjData=nil) then
    exit;
  SaveForUndo;
  Transform3DObject(ObjData^,taRotate,R,0,0,0);
  UpdateSizeLinks;
  Invalidate;
  if Assigned(FOnUpdate) then
    FOnUpdate(Self);
end;

procedure TEditRaster.Dotrim;
begin
  if (ObjData=nil) then
    exit;
  SaveForUndo;
  Trim3DObject(ObjData^);
  UpdateSizeLinks;
  Invalidate;
  if Assigned(FOnUpdate) then
    FOnUpdate(Self);
end;

procedure TEditRaster.DoSizeChange;
begin
  if not HoldMemoryResize and (ObjData<>nil) then
  begin
    SaveForUndo;
    Transform3DObject(ObjData^,taResize,0,XSize.Value,YSize.Value,ZSize.Value);
    Invalidate;
    if Assigned(FOnUpdate) then
      FOnUpdate(Self);
  end;
end;

procedure TEditRaster.SetOnChange(const Value: TNotifyEvent);
begin
  FOnChange := Value;
end;

procedure Register;
begin
  RegisterComponents('AK', [TEditRaster]);
end;

end.
