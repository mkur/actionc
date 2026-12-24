program loops;
type bytes = array[0..8191] of byte;
var flags: bytes absolute $8000;
    table: array[0..254] of byte absolute $8000;
    i: byte absolute $f0;
    value: byte absolute $f1;
    size: byte absolute $f2;
    prime8: byte absolute $e0;
    pass1028: byte absolute $e4;
    pass1899: byte absolute $e8;
    index: word absolute $e2;
    multiple: word absolute $e4;
    prime16: word absolute $e6;
    count1028: word absolute $e6;
    count1899: word absolute $e0;

procedure bsort;
begin
    for i := 0 to 254 do
        table[i] := 255 - i;
    for size := 253 downto 0 do
        for i := 0 to 253 do
            if table[i+1] < table[i] then begin
                value := table[i+1];
                table[i+1] := table[i];
                table[i] := value
            end
end;

procedure sieve1028;
begin
    for pass1028 := 9 downto 0 do begin
        count1028 := 0;
        FillChar(flags, 8192, 1);
        for prime8 := 2 to 91 do
            if flags[prime8] <> 0 then begin
                index := word(prime8) shl 1;
                while index <= 8191 do begin
                    flags[index] := 0;
                    inc(index, prime8)
                end
            end
    end;
    for index := 2 to 8191 do
        if flags[index] <> 0 then
            inc(count1028)
end;

procedure sieve1899;
begin
    for pass1899 := 9 downto 0 do begin
        FillChar(flags, 8192, 1);
        index := 0;
        count1899 := 0;
        while index <= 8191 do begin
            if flags[index] <> 0 then begin
                prime16 := index * 2 + 3;
                multiple := prime16 + index;
                while multiple <= 8191 do begin
                    flags[multiple] := 0;
                    inc(multiple, prime16)
                end;
                inc(count1899)
            end;
            inc(index)
        end
    end
end;

begin
    bsort;
    sieve1028;
    sieve1899
end.
