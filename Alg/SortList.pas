unit SortList;

interface

type
  SortType = ( NoSort,
               SortString,
               SortByte,
               SortWord,
               Sortsmallint,
               SortLongInt,
               SortFirst8,
               SortFirst16,
               SortFirst24,
               SortFirst32,
               SortFirst48,
               SortFirst64  );

  DataRecPtr = ^DataRecord;
  DataRecord = record
    Next   : DataRecPtr;
    Buffer : string;
  end;

  SortedList = object
    FilterDubbel : boolean;
    BeginLijst,
    TeLezen     : DataRecPtr;
    SortMethod  : SortType;
    DataSize    : word;
    constructor Init(Sort : SortType; Size : word);
    procedure   Add(var Data);
    procedure   ResetGet;
    function    Get(var Data : pointer) : boolean;
    destructor  Done;
  end;

implementation

type
  First8  = array[1..8 ] of char;
  First16 = array[1..16] of char;
  First24 = array[1..24] of char;
  First32 = array[1..32] of char;
  First48 = array[1..48] of char;
  First64 = array[1..64] of char;

constructor SortedList.Init(Sort : SortType; Size : word);
begin
  FilterDubbel := false;
  SortMethod := Sort;
  DataSize   := Size;
  BeginLijst := Nil;
end;

procedure SortedList.Add(var Data);
var
  ScanData,
  NieuweData : DataRecPtr;

  function Compare(var buf1,buf2) : boolean;
  var
    C : boolean;
  begin
    case SortMethod of
      SortString  : C := String(buf1)  <= String(buf2);
      SortByte    : C := byte(Buf1)    <= byte(Buf2);
      SortWord    : C := word(Buf1)    <= word(Buf2);
      Sortsmallint: C := smallint(Buf1) <= smallint(Buf2);
      SortLongInt : C := LongInt(Buf1) <= LongInt(Buf2);
      SortFirst8  : C := First8 (Buf1) <= First8 (Buf2);
      SortFirst16 : C := First16(Buf1) <= First16(Buf2);
      SortFirst24 : C := First24(Buf1) <= First24(Buf2);
      SortFirst32 : C := First32(Buf1) <= First32(Buf2);
      SortFirst48 : C := First48(Buf1) <= First48(Buf2);
      SortFirst64 : C := First64(Buf1) <= First64(Buf2);
      else          C := true;
    end;
    Compare := C;
  end;

begin
  if DataSize=0 then
    NieuweData := @Data
  else
  begin
    GetMem(NieuweData,DataSize+SizeOf(Pointer));
    Move(Data,NieuweData^.Buffer,DataSize);
  end;

  If BeginLijst=Nil then
  begin
    NieuweData^.Next := Nil;
    BeginLijst       := NieuweData;
  end
  else
  begin
    If (SortMethod=NoSort) or
       not Compare(BeginLijst^.Buffer,NieuweData^.Buffer) then
    begin
      NieuweData^.Next := BeginLijst;
      BeginLijst       := NieuweData;
    end
    else
    begin
      ScanData := BeginLijst;
      while (ScanData^.Next <> Nil                           ) and
            Compare(ScanData^.Next^.Buffer,NieuweData^.Buffer) do
      begin
        ScanData := ScanData^.Next;
      end;

      NieuweData^.Next := ScanData^.Next;
      ScanData^.Next   := NieuweData;
    end;
  end;
end;

procedure SortedList.ResetGet;
begin
  TeLezen := BeginLijst;
end;

function SortedList.Get(var Data : pointer) : boolean;
begin
  Get := false;
  If TeLezen = Nil then
    exit;
  Data := TeLezen;
  if DataSize<>0 then
    inc(longint(Data),4);
  TeLezen := TeLezen^.Next;
  Get := true;
end;

destructor SortedList.Done;
var
  hulp : DataRecPtr;
begin
  ResetGet;
  while TeLezen<>Nil do
  begin
    Hulp := Telezen^.Next;
    if DataSize<>0 then
      FreeMem(Telezen,DataSize+SizeOf(Pointer));
    TeLezen := hulp;
  end;
end;

end.