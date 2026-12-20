program PS3DKeyGen;
{$APPTYPE CONSOLE}
uses
  SysUtils;
var
  KeyChars : string[32] = 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789';
  Error : boolean;
  Name  : string[128];
  Key   : string[10];
  Tel   : integer;

  function GetLicenceKeyValue(Name,Key : string) : integer;
  var
    Tel : integer;
  begin
    Result := 0;
    if (length(Name)<4) or
       (length(Key)<>8) then
      exit;
    Name := UpperCase(trim(Name));
    for tel := length(Name) downto 1 do
      if Name[tel]=' ' then
        delete(Name,tel,1);
    Key  := UpperCase(trim(Key ));
    for tel := 1 to 123 do
      Result := Result*byte(Name[tel mod length(Name)+1])+((byte(Key[tel mod length(Key)+1]) shl 2) xor tel);
    if Result <0 then
      Result := Result*-3;
    while Result > 5000 do
      Result := Result div 19;
  end;

  function GetKey : string;
  var
    Tel : integer;
  begin
    Result := '';
    for tel := 1 to 8 do
      Result := Result + KeyChars[random(32)+1];
  end;

begin
  Error := false;
  Name := '';
  for tel := 1 to ParamCount do
    Name := trim(Name+' '+ParamStr(tel));
  if Name[1] in ['"',''''] then
    delete(Name,1,1);
  if Name[length(Name)] in ['"',''''] then
    delete(Name,length(Name),1);

  if (Name='') or (ParamCount=0) then
  begin
    writeln('There is no name given!');
    Error := true
  end
  else
  begin
    if (length(name)<4) then
    begin
      writeln('The name must have at least 3 characters!');
      Error := true;
    end;

    if (length(Name)>30) then
    begin
      writeln('The name is to long!');
      Error := true;
    end;
  end;

  if not Error then
  begin
    Tel := 0;
    repeat
      inc(tel);
      Key := GetKey;
    until (GetLicenceKeyValue(Name,Key) = 376) or (Tel > 100000);

    if GetLicenceKeyValue(Name,Key) = 376 then
    begin
      writeln('------------------------------------');
      writeln('Your registration information');
      writeln('------------------------------------');
      writeln('Name: ',Name);
      writeln('Key:  ',Key);
      writeln('------------------------------------');
    end
    else
    begin
      writeln('There was an error generating the key!');
      Error := true;
    end;
  end;

  if Error then
    writeln('Please contact me at www@puzzle.cx to get your registration information!')
end.
