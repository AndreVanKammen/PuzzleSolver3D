unit PuzzSplash;

interface

uses
  Windows, Messages, SysUtils, Classes, Graphics, Controls, Forms, Dialogs,
  jpeg, ExtCtrls, StdCtrls;

type
  TSplashForm = class(TForm)
    SplashPanel: TPanel;
    SplashImage: TImage;
    Timer1: TTimer;
    Label1: TLabel;
    procedure SplashImageClick(Sender: TObject);
    procedure Label1Click(Sender: TObject);
  private
    { Private declarations }
  public
    { Public declarations }
  end;

var
  SplashForm: TSplashForm;

implementation

uses
  PuzzMain;

{$R *.DFM}

procedure TSplashForm.SplashImageClick(Sender: TObject);
begin
  close;
end;

procedure TSplashForm.Label1Click(Sender: TObject);
begin
{!!!AK
   If Not LaunchWebBrowser(Label1.Caption,SW_SHOWNORMAL) then
      MessageBox(0,'Could not start the web browser, sorry!'+#13+
         'Please visit www.puzzle.cx manually.','',
         MB_ICONEXCLAMATION or MB_TASKMODAL);
}         
end;

end.
