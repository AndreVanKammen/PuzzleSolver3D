unit AkStrings;

interface

uses
  SysUtils,
  classes;

type
  TCharSet = set of Char;
  TCommandLineParser = class(TObject)
    ParamScheiding : TCharSet;
    CommandLine    : string;
    ParamCount     : integer;
    ParamStr       : array[1..200] of string;

    constructor Create(const pCommandLine : string; pScheiding : TCharSet);
    destructor Destroy; override;
    function CheckCommand(const pCmd : string) : boolean;
  end;

  THeaderHandler = class(TStringList)
    function GetParam(const Param : string) : string;
    function GetParamValue(const Param: string): string;
    function GetSubParamValue(const Param,SubParam: string): string;
  end;

function TrimCh(S : string; TrimSet : TCharSet) : string;
function ReplaceStr(S,Fnd,Rep : string) : string;

function SearchBuf(var Buf;
                       BufferLen  : integer;
                   var SearchData;
                       SearchLen  : integer;
                   var Wrap       : boolean) : integer;
function GetDataFromString(var S       : string;
                           var Buf;
                               MaxLen  : integer) : integer;

function LeftPad(const S : string; L: byte) : string;

implementation

function TrimCh(S : string; TrimSet : TCharSet) : string;
begin
{$B-}
  while (Length(S)>0) and (S[1] in TrimSet) do
    delete(S,1,1);
  while (Length(S)>0) and (S[length(S)] in TrimSet) do
    delete(S,length(S),1);
  TrimCh := S;
end;

function ReplaceStr(S,Fnd,Rep : string) : string;
var
  Tel : integer;
begin
  for tel := length(S)-Length(Fnd)+1 downto 1 do
    if copy(S,Tel,Length(Fnd))=Fnd then
    begin
      delete(S,Tel,Length(Fnd));
      insert(Rep,S,Tel);
    end;
  ReplaceStr := S;
end;

function SearchBuf(var Buf;
                       BufferLen  : integer;
                   var SearchData;
                       SearchLen  : integer;
                   var Wrap       : boolean) : integer;
var
  Buffer : array[0..2000000000] of byte absolute Buf;
  Search : array[0..2000000000] of byte absolute SearchData;
  Tel    : integer;
  Tel2   : integer;
begin
  Result := -1;
  Wrap   := false;
  for tel := 0 to BufferLen-1 do
  if buffer[tel]=Search[0] then
  begin
    Result := Tel;
    for tel2 := 1 to SearchLen-1 do
    begin
      if (tel+tel2)>=BufferLen then
      begin
        wrap := true;
        exit;
      end;
      if Buffer[tel+tel2]<>Search[tel2] then
      begin
        Result := -1;
        break;
      end;
    end;
    if Result<>-1 then
      break;
  end;
end;

function GetDataFromString(var S       : string;
                           var Buf;
                               MaxLen  : integer) : integer;
begin
  Result := Length(S);
  if Result>MaxLen then
    Result := MaxLen;
  move(S[1],Buf,Result);
  delete(S,1,Result);
end;

constructor TCommandLineParser.Create(const pCommandLine : string; pScheiding : TCharSet);
var
  Tel : integer;
  InScheiding : boolean;
begin
  inherited Create;
  ParamScheiding := pScheiding;
  CommandLine := TrimCh(pCommandLine,ParamScheiding);
  fillchar(ParamStr,SizeOf(ParamStr),0);

  if length(CommandLine)>0 then
  begin
    ParamCount := 1;
    InScheiding := false;
    for tel := 1 to length(CommandLine) do
    begin
      if InScheiding then
      begin
        if not(CommandLine[Tel] in ParamScheiding) then
          InScheiding := false;
      end;

      if not InScheiding then
      begin
        if CommandLine[Tel] in ParamScheiding then
        begin
          InScheiding := true;
          inc(ParamCount);
        end
        else
          ParamStr[ParamCount] := ParamStr[ParamCount]+CommandLine[Tel];
      end;
    end;
  end
  else
    ParamCount := 0;
end;

function TCommandLineParser.CheckCommand(const pCmd : string) : boolean;
begin
  CheckCommand := UpperCase(ParamStr[1])=UpperCase(pCmd);
end;

function THeaderHandler.GetParam(const Param : string) : string;
var
  Tel : integer;
  P   : integer;
begin
  Result := '';
  for tel := 0 to Count-1 do
  begin
    P := pos(':',Strings[tel])+1;
    if (P<>0) and
       (copy(AnsiUpperCase(Strings[tel]),1,Length(Param))=
        AnsiUpperCase(Param) ) and
        (Strings[tel][Length(Param)+1] in [' ',':']) then
    begin
      Result := copy(Strings[tel],P+1,500);
      exit;
    end;
  end;
end;

function THeaderHandler.GetParamValue(const Param : string) : string;
var
  P : integer;
begin
  Result := GetParam(Param);
  P := pos(';',Result);
  if P<>0 then
    Result := copy(Result,1,P-1);
end;

function THeaderHandler.GetSubParamValue(const Param,SubParam : string) : string;
var
  P : integer;
begin
  Result := GetParam(Param);
  P := pos(AnsiUpperCase(SubParam),AnsiUpperCase(Result));
  while P<>0 do
  begin
    system.delete(Result,1,P+length(SubParam)-1);
    Result := trim(Result);
    if Result[1]='=' then
    begin
      system.delete(Result,1,1);
      P := pos(';',Result);
      if P<>0 then
        Result := copy(Result,1,P-1);
      Result := TrimCh(Result,['"']);
      exit;
    end;
    P := pos(AnsiUpperCase(SubParam),AnsiUpperCase(Result));
  end;
  Result := '';
end;


function LeftPad(const S : string; L: byte) : string;
begin
  Result := S;
  while Length(Result)<L do
    Result := Result+' ';
end;

destructor TCommandLineParser.Destroy;
begin
  inherited;
end;

end.
