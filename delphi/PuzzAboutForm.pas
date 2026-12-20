unit PuzzAboutForm;

interface

uses
  PuzzDef,
  Dialogs,
  Windows, Classes, Graphics, Forms, Controls, StdCtrls,
  Buttons, ExtCtrls, jpeg;

type
  TAboutBox = class(TForm)
    Panel1: TPanel;
    Panel2: TPanel;
    NameLabel: TLabel;
    NameEdit: TEdit;
    SpeedButton2: TSpeedButton;
    SpeedButton1: TSpeedButton;
    KeyEdit: TEdit;
    KeyLabel: TLabel;
    Panel3: TPanel;
    Image3: TImage;
    Label1: TLabel;
    Timer1: TTimer;
    procedure Image1Click(Sender: TObject);
    procedure SpeedButton1Click(Sender: TObject);
    procedure Timer1Timer(Sender: TObject);
    procedure FormShow(Sender: TObject);
    procedure Label5Click(Sender: TObject);
    procedure KeyEditKeyPress(Sender: TObject; var Key: Char);
  private
    { Private declarations }
  public
    { Public declarations }
  end;

var
  AboutBox: TAboutBox;

implementation

{$R *.DFM}

procedure TAboutBox.Image1Click(Sender: TObject);
begin
  ModalResult := mrCancel;
end;

procedure TAboutBox.SpeedButton1Click(Sender: TObject);
begin
  if ValidKey(NameEdit.Text,KeyEdit.Text) then
  begin
    LicenceName := NameEdit.Text;
    LicenceKey  := KeyEdit.Text;
    PuzReg.WriteString('LicenceName',LicenceName);
    PuzReg.WriteString('LicenceKey', LicenceKey );
    ShowMessage('Thank you for registering.');
    ModalResult := mrOK;
  end
  else
    ShowMessage('Not a valid key!');
end;

procedure TAboutBox.Timer1Timer(Sender: TObject);
begin
  if Label1.Top <=50 then
    Timer1.Enabled := false;
  Label1.Top := Label1.Top-1;
end;

procedure TAboutBox.FormShow(Sender: TObject);
begin
  Label1.Caption := 'Puzzelsolver 3D'#13+
                    'Version '+VersionNumber+#13+
                    '© Copyright 2000'#13+
                    'KMN software';

//  OKButton.Visible := not DemoMode;

  if not DemoMode then
  begin
    Panel2.Visible := false;
    Label1.Caption := Label1.Caption+#13+
                      'Registered to'+#13+
                      LicenceName;
  end;

  if not Timer1.Enabled then
  begin
    Label1.Top := Label1.Top+Panel3.Height-50;
    Timer1.Enabled := true;
  end;
end;

procedure TAboutBox.Label5Click(Sender: TObject);
begin
{!!!AK
   If Not LaunchWebBrowser(Label5.Caption,SW_SHOWNORMAL) then
      MessageBox(0,'Could not start the web browser, sorry!'+#13+
         'Please visit www.puzzle.cx manually.','',
         MB_ICONEXCLAMATION or MB_TASKMODAL);
}
end;

procedure TAboutBox.KeyEditKeyPress(Sender: TObject; var Key: Char);
begin
  if Key=#13 then
    SpeedButton1.OnClick(Self);
end;

end.

