unit AnimatedImageList;

interface

uses
  Windows, Messages, SysUtils, Classes, Graphics, Controls, Forms, Dialogs,
  ExtCtrls;

type
  TFPSRange = 1..30;
  TAnimatedImageList = class(TPaintBox)
  private
    { Private declarations }
    mTimer1    : TTimer;
    mPosition  : integer;
    mImageList : TImageList;
    mFPS       : TFPSRange;

    procedure Timer1Timer(Sender: TObject);
    procedure WriteImageList(pImageList : TImageList);
    procedure WriteFPS(pFPS : TFPSRange);
  protected
    { Protected declarations }
    procedure CMMouseEnter(var Message: TMessage); message CM_MOUSEENTER;
    procedure CMMouseLeave(var Message: TMessage); message CM_MOUSELEAVE;
  public
    { Public declarations }
    constructor Create(AOwner : TComponent); override;
    destructor  Destroy; override;

  published
    { Published declarations }
    property  ImageList    : TImageList read mImageList write WriteImageList default nil;
    property  FramesPerSec : TFPSRange  read mFPS       write WriteFPS;
    procedure Paint; override;
  end;

procedure Register;

implementation

procedure TAnimatedImageList.WriteImageList(pImageList : TImageList);
begin
  mImageList := pImageList;
  mPosition := 0;
  ClientWidth  := pImageList.Width;
  ClientHeight := pImageList.Height;
end;

procedure TAnimatedImageList.WriteFPS(pFPS : TFPSRange);
begin
  mFPS := pFPS;
  mTimer1.Interval := 1000 div mFPS;
end;

procedure TAnimatedImageList.Timer1Timer(Sender: TObject);
begin
  if not assigned(mImageList) then
    exit;

  if Enabled or (mPosition<>0) then
  begin
    if mPosition=mImageList.Count then
      mPosition := 0
    else
      inc(mPosition);
    mImageList.Draw(Canvas,1,1,mPosition);
  end;
end;

constructor TAnimatedImageList.Create(AOwner : TComponent);
begin
  inherited Create(AOwner);

  mTimer1 := TTimer.Create(self);
  mTimer1.Enabled := true;
  mTimer1.OnTimer := Timer1Timer;

  mPosition := 0;
  mImageList := Nil;
  FramesPerSec := 15;
end;

procedure TAnimatedImageList.Paint;
begin
  if assigned(mImageList) then
    mImageList.Draw(Canvas,1,1,mPosition);
end;

destructor TAnimatedImageList.Destroy;
begin
  mTimer1.Destroy;

  inherited Destroy;
end;


procedure Register;
begin
  RegisterComponents('AK', [TAnimatedImageList]);
end;

procedure TAnimatedImageList.CMMouseEnter(var Message: TMessage);
begin
  inherited;
  Enabled := true;
end;

procedure TAnimatedImageList.CMMouseLeave(var Message: TMessage);
begin
  inherited;
  Enabled := false;
end;

end.

