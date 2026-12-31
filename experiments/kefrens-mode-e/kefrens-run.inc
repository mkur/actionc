PROC PrepareFrame()
  BYTE i

  ClearLines()
  ripple=@fast+fastPhase
  swell=@slow+frame
  FOR i=0 TO ROWS-1 DO
    positions(i)=ripple(i)+swell(i)
  OD

  ; Let the shadow change hue a little ahead of the body.
  body=(frame AND $F0)%$08
  shadow=((frame+40) AND $F0)%$04

  ; 13*59 = 3*256-1. The fast wave backs up one angle unit while
  ; the slow wave advances three. Both return home after 256 frames.
  fastPhase==+59
  frame==+1
RETURN

PROC Run()
  BYTE tick

  fastPhase=0
  frame=0
  OS.CH=OS.NO_KEY
  ; Let the OS install the new display list before the first stroke.
  tick=OS.RTCLOK_LO
  WHILE OS.RTCLOK_LO=tick DO OD
  WHILE OS.CH=OS.NO_KEY DO
    PrepareFrame()

    ; Catch the change to the lead pair by polling VCOUNT directly.
    ; Right after WSYNC, VCOUNT can still report the preceding pair.
    WHILE ANTIC.VCOUNT=FIRST_LINE/2-2 DO OD
    WHILE ANTIC.VCOUNT<>FIRST_LINE/2-2 DO OD

    ; The OS refreshes the hardware colors at vertical blank. Leave
    ; its palette shadows alone and load ours in the blank lines.
    GTIA.COLBAK=0
    GTIA.COLPF0=shadow
    ANTIC.WSYNC=0
    GTIA.COLPF1=body
    GTIA.COLPF2=$0E
    ANTIC.WSYNC=0
    Raster()
    ANTIC.WSYNC=0
  OD
  OS.CH=OS.NO_KEY
RETURN

PROC Main()
  oldList=OS.SDLST
  oldDMA=OS.SDMCTL
  oldMode=OS.GPRIOR
  OS.SDMCTL=0
  ANTIC.DMACTL=0

  BuildStrokes()
  BuildWaves()
  BuildList()
  OS.SDLST=LIST_BASE
  OS.GPRIOR=0
  OS.SDMCTL=ANTIC.NORMAL_PLAYFIELD_DMA
  Run()

  OS.SDMCTL=0
  ANTIC.DMACTL=0
  OS.SDLST=oldList
  OS.GPRIOR=oldMode
  OS.SDMCTL=oldDMA
RETURN
