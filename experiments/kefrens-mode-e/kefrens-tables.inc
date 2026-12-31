CONST BYTE BLANKS=3, FIRST_LINE=8+8*BLANKS, ROWS=96, WIDTH=40
CONST CARD LIST_BASE=$5000, EVEN_LINE=$5400, PAGE_SIZE=256

BYTE ARRAY displayList(1024)=LIST_BASE
BYTE ARRAY evenLine(WIDTH)=EVEN_LINE
BYTE ARRAY positions(ROWS)=$5440

; Precompute the byte column and four shifted ink bytes at each possible
; horizontal position. The two masks preserve pixels outside the stroke.
; Page alignment keeps every indexed read at four cycles.
CONST BYTE POSITION_COUNT=137, MARGIN=6
BYTE ARRAY column(POSITION_COUNT)=$5900
BYTE ARRAY keepLeft(POSITION_COUNT)=$5A00,keepRight(POSITION_COUNT)=$5B00
BYTE ARRAY ink0(POSITION_COUNT)=$5C00,ink1(POSITION_COUNT)=$5D00,
           ink2(POSITION_COUNT)=$5E00,ink3(POSITION_COUNT)=$5F00

; Double the tables so no window wraps partway down the screen.
BYTE ARRAY fast(512)=$5500,slow(512)=$5700
BYTE POINTER ripple=$E0,swell=$E2
BYTE fastPhase,frame

BYTE shadow,body

CARD oldList
BYTE oldDMA,oldMode

; The three zeros on either side provide padding for all four alignments.
; A white rim, a colored body and a darker edge.
BYTE ARRAY stroke(19)=[
  0 0 0
  3 3 3 3 2 2 2 2 2 1 1 1 1
  0 0 0
]

BYTE FUNC Pack(BYTE i)
RETURN((stroke(i) LSH 6)%(stroke(i+1) LSH 4)%(stroke(i+2) LSH 2)%stroke(i+3))

PROC BuildStrokes()
  BYTE ARRAY left(4)=[$00 $C0 $F0 $FC],right(4)=[$3F $0F $03 $00]
  BYTE i,x,shift,start,a,b,c,d

  ; Pack each alignment once. Repeat it every four pixels to let the
  ; raster use the pixel position directly as its only table index.
  FOR i=0 TO 3 DO
    shift=(i+MARGIN) AND 3
    start=3-shift
    a=Pack(start)
    b=Pack(start+4)
    c=Pack(start+8)
    d=Pack(start+12)

    x=i
    WHILE x<POSITION_COUNT DO
      column(x)=(x+MARGIN) RSH 2
      keepLeft(x)=left(shift)
      keepRight(x)=right(shift)
      ink0(x)=a
      ink1(x)=b
      ink2(x)=c
      ink3(x)=d
      x==+4
    OD
  OD
RETURN

; Approximate a sine wave with a parabola. For the first quarter,
; distance = round(radius*i*(128-i)/4096). The numerator increases by
; 127*radius, 125*radius, 123*radius, ... so we can generate the curve
; by adding delta and reducing it by 2*radius at each step.
; Limit the rise near the centre line, then reflect the quarter wave.
PROC BuildWave(BYTE ARRAY dst, BYTE stride,radius)
  CONST BYTE MAX_STEP=7
  BYTE ARRAY arc(256)
  BYTE i,angle,distance,height,limit,remainder
  CARD fraction,delta

  ; Keep whole pixels in distance and 12 fractional bits in fraction.
  ; Start half a pixel ahead to round to the nearest pixel.
  distance=0
  fraction=2048
  delta=((CARD(radius) LSH 8) RSH 1)-radius
  limit=0
  remainder=stride RSH 1
  FOR i=0 TO 64 DO
    height=distance
    IF height>limit THEN height=limit FI
    arc(i)=radius+height
    arc(128-i)=radius+height
    arc(128+i)=radius-height
    IF i THEN arc(PAGE_SIZE-i)=radius-height FI

    ; Advance the rounded limit i*MAX_STEP/stride without a division.
    remainder==+MAX_STEP
    WHILE remainder>=stride DO
      remainder==-stride
      limit==+1
    OD

    fraction==+delta
    distance==+(fraction RSH 12)
    fraction=fraction AND $0FFF
    delta==-(radius+radius)
  OD

  angle=0
  i=0
  DO
    dst(i)=arc(angle)
    dst(PAGE_SIZE+i)=arc(angle)
    angle==+stride
    i==+1
  UNTIL i=0
  OD
RETURN

PROC BuildWaves()
  ; The slow wave moves at most four pixels per pair. Limiting the
  ; fast wave to seven leaves two pixels of overlap in a 13-pixel stroke.
  BuildWave(fast,13,23)
  BuildWave(slow,3,45)
RETURN
