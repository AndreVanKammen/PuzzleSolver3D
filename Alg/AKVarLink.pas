unit AKVarLink;

interface

uses
  Windows, stdCtrls, SysUtils, Classes, extCtrls, ComCtrls, Buttons, Menus;

type
  TVarLink = class;
  TLinkVar = Class
  private
    NotifyList    : TVarLink;
    Next   : TLinkVar;
    function GetString: string;                          virtual; abstract;
    procedure SetString(const Value: string);            virtual; abstract;
  public
    CurrentVarLink : TVarLink;
    InUpdate       : boolean;

    procedure AddVarLink(VarLink : TVarLink);
    procedure UpdateAllVarLinks;
    destructor Destroy; override;

    property  Str : string Read GetString write SetString;
  end;

  TVarLinkShowFunc = function(VL : TLinkVar) : string;

  TIntegerLinkVar = Class(TLinkVar)
  private
    procedure SetValue(const Value: integer);
    function GetString: string;                          override;

    procedure SetString(const Value: string);            override;
  public
    fValue : integer;

    property Value : integer read fValue write SetValue;
  end;

  TBooleanLinkVar = Class(TLinkVar)
  private
    procedure SetValue(const Value: boolean);
    function GetString: string;                          override;
    procedure SetString(const Value: string);            override;
  public
    fValue : boolean;
    property Value : boolean read fValue write SetValue;
  end;

  PVarLink = ^TVarLink;
  TVarLink = class
    Next    : TVarLink;
    LinkVar : TLinkVar;
    procedure SetValue; virtual; abstract;
  private
    function CheckVCLThread: boolean;
  end;

  TScrollBarVar  = (sbvMax,sbvMin,sbvPos);
  TScrollBarLink = class(TVarLink)
    fScrollBar  : TScrollBar;
    LinkVarType : TScrollBarVar;
    OldChange   : TNotifyEvent;

    constructor Create(var PScrollBar : TScrollBar; ScrollBarVar : TScrollBarVar);
    procedure SetValue; override;
    procedure GetValue(Sender: TObject);
  end;

  TTrackBarVar  = (tbvMax,tbvMaxInvert,tbvMin,tbvPos,tbvPosInvert);
  TTrackBarLink = class(TVarLink)
    fTrackBar   : TTrackBar;
    LinkVarType : TTrackBarVar;
    OldChange   : TNotifyEvent;

    constructor Create(var PTrackBar : TTrackBar; TrackBarVar : TTrackBarVar);
    procedure SetValue; override;
    procedure GetValue(Sender: TObject);
  end;

  TEditTextLink = class(TVarLink)
    fEdit : TEdit;
    OldChange   : TNotifyEvent;
    fShowFunc : TVarLinkShowFunc;

    constructor Create(var PEdit : TEdit; ShowFunc : TVarLinkShowFunc = nil);
    procedure SetValue; override;
    procedure GetValue(Sender: TObject);
  end;

  TSpeedButtonDownLink = class(TVarLink)
    fButton  : TSpeedButton;
    OldClick : TNotifyEvent;

    constructor Create(var PButton : TSpeedButton);
    procedure SetValue; override;
    procedure GetValue(Sender: TObject);
  end;

  TCheckBoxCheckedLink = class(TVarLink)
    fCheckBox: TCHeckBox;
    OldClick : TNotifyEvent;

    constructor Create(var PCheckBox : TCHeckBox);
    procedure SetValue; override;
    procedure GetValue(Sender: TObject);
  end;

  TControlEnabledLink = class(TVarLink)
    fControl : TToolButton;

    constructor Create(var PControl : TToolButton);
    procedure SetValue; override;
  end;

  TMenuItemEnabledLink = class(TVarLink)
    fMenuItem : TMenuItem;

    constructor Create(var PMenuItem : TMenuItem);
    procedure SetValue; override;
  end;

  TProc = Procedure of object;
  TProcedureLink = class(TVarLink)
    ChangeProc : TProc;
    constructor Create(Proc : TProc);
    procedure SetValue; override;
  end;

  TUpdateVarlink = class
    UpdateFirst : TLinkVar;
    UpdateTimer : TTimer;
    Locker      : TRTLCriticalSection;

    procedure DoUpdate( Comp : TObject);
    constructor Create;
    destructor Destroy; override;
  private
    procedure AddUpdate(var Comp: TLinkVar);
  end;

const
  UpdateVarlink : TUpdateVarlink = nil;

function ShowIntDiv10WidthDecimal(VL : TLinkVar) : string;

implementation

function ShowIntDiv10WidthDecimal(VL : TLinkVar) : string;
begin
  Result := Format('%.1f',[TIntegerLinkVar(VL).Value / 10]);
end;
{ TLinkVar }

procedure TLinkVar.AddVarLink(VarLink : TVarLink);
var
  ZoekVar : TVarLink;
begin
  VarLink.LinkVar := Self;
  if NotifyList=Nil then
    NotifyList := VarLink
  else
  begin
    ZoekVar := NotifyList;
    while ZoekVar.Next<>Nil do
      ZoekVar := ZoekVar.Next;
    ZoekVar.Next := VarLink;
  end;
  VarLink.SetValue;
end;

destructor TLinkVar.Destroy;
var
  ZoekVar    : TVarLink;
  DisposeVar : TVarLink;
begin
  ZoekVar := NotifyList;
  while ZoekVar<>Nil do
  begin
    DisposeVar := ZoekVar;
    ZoekVar := ZoekVar.Next;
    DisposeVar.Free;
  end;
  inherited;
end;

procedure TLinkVar.UpdateAllVarLinks;
var
  ScanVar : TVarLink;
begin
  {Beveiliging tegen recursief aanroepen}
  if InUpdate then
    exit;
  InUpdate := true;
  ScanVar := NotifyList;
  while ScanVar<>Nil do
  begin
    if ScanVar<>CurrentVarLink then
      ScanVar.SetValue;
    ScanVar := ScanVar.Next;
  end;
  InUpdate := false;
end;

{ TIntegerLinkVar }

function TIntegerLinkVar.GetString: string;
begin
  Result := IntToStr(Value);
end;

procedure TIntegerLinkVar.SetString(const Value: string);
begin
  try
    SetValue(StrToInt(Value));
  except
    SetValue(0);
  end;
end;

procedure TIntegerLinkVar.SetValue(const Value: integer);
begin
  if fValue <> Value then
  begin
    fValue := Value;
    UpdateAllVarLinks;
  end;
end;

{ TBooleanLinkVar }

function TBooleanLinkVar.GetString: string;
const
  NoYes : array[false..true] of string[3] = ('No','Yes');
begin
  Result := NoYes[Value];
end;

procedure TBooleanLinkVar.SetString(const Value: string);
begin
  SetValue(Value[1] in ['F','N','0']);
end;

procedure TBooleanLinkVar.SetValue(const Value: boolean);
begin
  if fValue <> Value then
  begin
    fValue := Value;
    UpdateAllVarLinks;
  end;
end;

{ TVarLink }

function TVarLink.CheckVCLThread : boolean;
begin
  {Zitten we niet in de main VCL thread dan wachten}
  Result := GetCurrentThreadID = MainThreadID;
  if not Result then
    UpdateVarLink.AddUpdate(LinkVar);
    {!!!! toevoegen aan later te updaten shit op timer die wel in de VCL draait};
end;


{ TScrollBarPosLink }

constructor TScrollBarLink.Create(var PScrollBar : TScrollBar; ScrollBarVar : TScrollBarVar);
begin
  inherited Create;
  fScrollBar := PScrollBar;
  OldChange := fScrollBar.OnChange;
  fScrollBar.OnChange := GetValue;
  LinkVarType := ScrollBarVar;
end;

procedure TScrollBarLink.GetValue(Sender: TObject);

  function GetVar: Integer;
  begin
    case LinkVarType of
      sbvMax: Result := fScrollBar.Max;
      sbvMin: Result := fScrollBar.Min;
      sbvPos: Result := fScrollBar.Position;
      else    Result := 0;
    end;
  end;


begin
  {Niet als we gescanned worden anders krijg je lusjes}
  LinkVar.CurrentVarLink := Self;
  if false and (LinkVar is TIntegerLinkVar) then
    TIntegerLinkVar(LinkVar).Value := GetVar
  else
  begin
    try
      LinkVar.Str := IntToStr(GetVar);
    except
    end;
  end;
  LinkVar.CurrentVarLink := nil;
  if assigned(OldChange) then
    OldChange(Sender);
end;

procedure TScrollBarLink.SetValue;

  procedure SetVar(I : Integer);
  begin
    case LinkVarType of
      sbvMax: fScrollBar.Max := I;
      sbvMin: fScrollBar.Min := I;
      sbvPos: fScrollBar.Position := I;
    end;
  end;

begin
  if not CheckVCLThread then
    exit;

  if LinkVar is TIntegerLinkVar then
    SetVar(TIntegerLinkVar(LinkVar).fValue)
  else
  begin
    try
      SetVar(StrToInt(LinkVar.Str));
    except
    end;
  end;
end;


{ TTrackBarPosLink }

constructor TTrackBarLink.Create(var PTrackBar : TTrackBar; TrackBarVar : TTrackBarVar);
begin
  inherited Create;
  fTrackBar := PTrackBar;
  OldChange := fTrackBar.OnChange;
  fTrackBar.OnChange := GetValue;
  LinkVarType := TrackBarVar;
end;

procedure TTrackBarLink.GetValue(Sender: TObject);

  function GetVar: Integer;
  begin
    case LinkVarType of
      tbvMaxInvert,
      tbvMax: Result := fTrackBar.Max;
      tbvMin: Result := fTrackBar.Min;
      tbvPos: Result := fTrackBar.Position;
      tbvPosInvert: Result := fTrackBar.Max-fTrackBar.Position+fTrackBar.Min;
      else    Result := 0;
    end;
  end;

begin
  {Niet als we gescanned worden anders krijg je lusjes}
  LinkVar.CurrentVarLink := Self;
  if false and (LinkVar is TIntegerLinkVar) then
    TIntegerLinkVar(LinkVar).Value := GetVar
  else
  begin
    try
      LinkVar.Str := IntToStr(GetVar);
    except
    end;
  end;
  LinkVar.CurrentVarLink := nil;
  if assigned(OldChange) then
    OldChange(Sender);
end;

procedure TTrackBarLink.SetValue;

  procedure SetVar(I : Integer);
  var
    NewPos : integer;
  begin
    case LinkVarType of
      tbvMax: fTrackBar.Max := I;
      tbvMaxInvert:
      begin
        NewPos := fTrackBar.Position+I-fTrackBar.Max;
        fTrackBar.Max := I;
        fTrackBar.Position := NewPos;
        if assigned(fTrackBar.OnChange) then
          fTrackBar.OnChange(Self);
      end;
      tbvMin: fTrackBar.Min := I;
      tbvPos: fTrackBar.Position := I;
      tbvPosInvert: fTrackBar.Position := fTrackBar.Max-I+fTrackBar.Min;
    end;
  end;

begin
  if not CheckVCLThread then
    exit;

  if LinkVar is TIntegerLinkVar then
    SetVar(TIntegerLinkVar(LinkVar).fValue)
  else
  begin
    try
      SetVar(StrToInt(LinkVar.Str));
    except
    end;
  end;
end;

{ TEditTextLink }
constructor TEditTextLink.Create(var PEdit : TEdit; ShowFunc : TVarLinkShowFunc);
begin
  fShowFunc := ShowFunc;
  inherited Create;
  fEdit := PEdit;
  OldChange := fEdit.OnChange;
  fEdit.OnChange := GetValue;
end;

procedure TEditTextLink.GetValue(Sender: TObject);
begin
  if not assigned(fShowFunc) then
  begin
    LinkVar.CurrentVarLink := Self;
    LinkVar.Str := fEdit.Text;
    LinkVar.CurrentVarLink := nil;
  end;  
  if assigned(OldChange) then
    OldChange(Sender);
end;

procedure TEditTextLink.SetValue;
begin
  if not CheckVCLThread then
    exit;

  if assigned(fShowFunc) then
    fEdit.Text := fShowFunc(LinkVar)
  else
    fEdit.Text := LinkVar.Str;
end;

{ TSpeedButtonDownLink }
constructor TSpeedButtonDownLink.Create(var PButton: TSpeedButton);
begin
  inherited Create;

  fButton := PButton;
  OldClick := fButton.OnClick;
  fButton.OnClick := GetValue;
end;

procedure TSpeedButtonDownLink.GetValue(Sender: TObject);
begin
  if LinkVar is TBooleanLinkVar then
    TBooleanLinkVar(LinkVar).Value := fButton.Down;

  if assigned(OldClick) then
    OldClick(Sender);
end;

procedure TSpeedButtonDownLink.SetValue;
begin
  if not CheckVCLThread then
    exit;

  if LinkVar is TBooleanLinkVar then
    fButton.Down := TBooleanLinkVar(LinkVar).Value;
end;

{ TCheckBoxCheckedLink }
constructor TCheckBoxCheckedLink.Create(var PCheckBox: TCHeckBox);
begin
  inherited Create;

  fCheckBox := PCheckBox;
  OldClick  := fCheckBox.OnClick;
  fCheckBox.OnClick := GetValue;
end;

procedure TCheckBoxCheckedLink.GetValue(Sender: TObject);
begin
  if LinkVar is TBooleanLinkVar then
    TBooleanLinkVar(LinkVar).Value := fCheckBox.Checked;

  if assigned(OldClick) then
    OldClick(Sender);
end;

procedure TCheckBoxCheckedLink.SetValue;
begin
  if not CheckVCLThread then
    exit;

  if LinkVar is TBooleanLinkVar then
    fCheckBox.Checked := TBooleanLinkVar(LinkVar).Value;
end;

{ TControlEnabledLink }

constructor TControlEnabledLink.Create(var PControl: TToolButton);
begin
  FControl := PControl;
end;

procedure TControlEnabledLink.SetValue;
begin
  if not CheckVCLThread then
    exit;

  if LinkVar is TBooleanLinkVar then
    FControl.Enabled := TBooleanLinkVar(LinkVar).Value;
end;

{ TMenuItemEnabledLink }

constructor TMenuItemEnabledLink.Create(var PMenuItem: TMenuItem);
begin
  FMenuItem := PMenuItem;
end;

procedure TMenuItemEnabledLink.SetValue;
begin
  if not CheckVCLThread then
    exit;

  if LinkVar is TBooleanLinkVar then
    FMenuItem.Enabled := TBooleanLinkVar(LinkVar).Value;
end;

{ TProcedureLink }

constructor TProcedureLink.Create(Proc : TProc);
begin
  inherited Create;
  ChangeProc := Proc;
end;

procedure TProcedureLink.SetValue;
begin
  ChangeProc;
end;

{ TUpdateVarlink }

constructor TUpdateVarlink.Create;
begin
  inherited;
  InitializeCriticalSection(Locker);

  UpdateTimer := TTimer.Create(nil);
  UpdateTimer.Interval := 100;
  UpdateTimer.Enabled := true;
  UpdateTimer.OnTimer := DoUpdate;
end;

destructor TUpdateVarlink.Destroy;
begin
  inherited;

  UpdateTimer.Destroy;

  DeleteCriticalSection(Locker);
end;

procedure TUpdateVarlink.DoUpdate( Comp : TObject);
var
  NewUpdate : TLinkVar;
begin
  EnterCriticalSection(Locker);
  NewUpdate := UpdateFirst;
  while NewUpdate<>nil do
  begin
    NewUpdate.UpdateAllVarLinks;
    NewUpdate := NewUpdate.Next;
  end;
  UpdateFirst := nil;
  LeaveCriticalSection(Locker);
end;

procedure TUpdateVarlink.AddUpdate(var Comp : TLinkVar);
var
  Zoek : TLinkVar;
begin
  EnterCriticalSection(Locker);
  if UpdateFirst=nil then
  begin
    UpdateFirst := Comp;
    UpdateFirst.Next := nil;
  end
  else
  begin
    Zoek := UpdateFirst;
    while Zoek<>nil do
    begin
      if Zoek = Comp then
      begin
        LeaveCriticalSection(Locker); {we hebben 'm al toegevoegd}
        exit;
      end;

      if Zoek.Next=nil then
      begin
        Zoek.Next := Comp;
        Comp.Next := Nil;
        break;
      end
      else
        Zoek := Zoek.Next;
    end;
  end;
  LeaveCriticalSection(Locker);
end;


initialization
  UpdateVarlink := TUpdateVarlink.Create;
finalization
  UpdateVarlink.Destroy;
end.
