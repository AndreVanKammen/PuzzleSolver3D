unit PuzzKeyGenU;

interface

uses
  PuzzDef,

  Windows, Messages, SysUtils, Classes, Graphics, Controls, Forms, Dialogs,
  StdCtrls;

type
  TForm1 = class(TForm)
    Button1: TButton;
    Edit1: TEdit;
    Edit2: TEdit;
    Label1: TLabel;
    Label2: TLabel;
    procedure Button1Click(Sender: TObject);
  private
    { Private declarations }
  public
    { Public declarations }
  end;

var
  Form1: TForm1;

implementation

{$R *.DFM}
var
  KeyChars : string[32] = 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789';

procedure TForm1.Button1Click(Sender: TObject);
var
  Tel : integer;

  function GetKey : string;
  var
    Tel : integer;
  begin
    Result := '';
    for tel := 1 to 8 do
      Result := Result + KeyChars[random(32)+1];
  end;

begin
  Tel := 0;
  if (length(Edit1.Text)<4) then
    Edit2.Text := 'Name must have more then 3 characters!'
  else
  repeat
    inc(tel);
    Edit2.Text := GetKey;
    if (tel mod 255)=0 then
      Application.ProcessMessages;
  until GetLicenceKeyValue(Edit1.Text,Edit2.Text) = 376;
{  Label1.Caption := intToStr(Tel);}
end;

end.

{  Label1.Caption := IntToStr(GetLicenceKeyValue(Edit1.Text,Edit2.Text));}

