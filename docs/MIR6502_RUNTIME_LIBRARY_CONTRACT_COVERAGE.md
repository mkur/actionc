# MIR6502 runtime and library contract coverage

The [design](MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md) separates canonical
inputs, guaranteed results, possible observations and successful-return writes.
The resolver's selected implementation is the authority for the contracts below.
Contracts do not grant purity, instruction motion or flag provenance.

## Runtime helpers

| Group | Supported facts | Remaining boundary |
| --- | --- | --- |
| SArgs | A, X, Y and later ABI lanes, contiguous frame definitions, successful scratch writes, selected body/dependencies | Own-frame ZP scattering remains unsupported. Capture facts cover representable incoming ZP lanes, currently 5–96 bytes. |
| MulByte, Mul, Lsh, Rsh | Canonical inputs/results and successful writes | Source caller eligibility remains separate. |
| Mul32, Lsh32, Rsh32 | All input/result bytes, including `$C4–$C7` | Public LONG metadata is separately supported by the [wide ABI contract](MIR6502_WIDE_ROUTINE_ABI_DESIGN.md); private helper homes remain distinct. |
| Division/remainder, signed/unsigned, narrow/wide, shared divmod | Successful results and writes | Full effects retain Error observations and the zero-divisor stop. |
| Fault | Existing terminal full effects | No returning result or preservation certificate. |
| Unsupported/custom replacements | Existing conservative effects | No default-body certificate is borrowed. |

## Physical observations

The [provider rule](MIR6502_RUNTIME_PROVIDER_CONSISTENCY_DESIGN.md)
distinguishes a reviewed call from an independent observer. The
[collector](../src/mir6502/runtime_contracts/observations.rs) checks
current bindings and all entrances to a shared operand. Each consumer
can remove only the restrictions it can check independently.

| Consumer | Checked at the call | Restrictions that remain |
|---|---|---|
| [SArgs and row address scratch checks](../src/mir6502/late_cleanup/row_reads.rs) | A canonical [Atari FPP call](../src/mir6502/ir.rs#L1464) confines its zero-page reads and writes to `$D4–$FF`. | Every changed byte must be outside that workspace. A matching ROM address alone gives no guarantee. The call remains a barrier when tracing earlier definitions. |
| Pointer retention | Canonical SArgs captures of 5–96 bytes. The indexed read takes its first three bytes from A/X/Y after the helper stores those registers. | Preserve `$A3` through the largest supplied lane, stack, descriptor, BREAK and independent numeric reads. No SYS wrapper gains a general scratch read bound. |
| Named parameter and local placement | MoveBlock, SetBlock and Zero use `$A0–$A3` within an invocation. | Keep incoming lanes, including `$A4/$A5`, caller buffers, redirectable destinations and live objects across writes. |
| Named placement for graphics and CIO | SetColor, Graphics, Plot, Locate, DrawTo, Fill and the reviewed character, open/close, XIO, string and numeric output paths. Only reviewed `$A0–$A3` operands qualify. | Keep display and device state, user buffers, FPP storage and the applicable error continuation. An entry workspace alone cannot prove preservation. |
| Named placement for memory and sound | Peek and PeekC share the read body. PokeC uses Poke's pointer. Sound needs a proven voice from 0 to 3. | Preserve the second read and redirected second store, hardware registers and incoming volume. Unknown addresses or voices provide no new preservation guarantees. |
| Other SYS families and independent consumers | No new exemptions. | Retain physical observations for unreviewed paths and for spill placement, fixed sharing, persistent storage, terminal cleanup and pruning. |

The multiplier still uses the [union of both implementations](../src/mir6502/runtime_contracts/signatures.rs).
It covers `$82–$87`, `$C0–$C2`, `$C6/$C7` and `$D3`. ROM and standalone
use different multiply temporaries and sign bytes. See the
[paired measurements and controls](benchmarks/6502-provider-consistency/README.md).

## Public SYS implementations

Both supported providers retain the original typed interface identity. Linked
implementations additionally retain body, relocation and fallthrough evidence.
Changed evidence invalidates the contract. Shared cartridge addresses do not
merge interface signatures: `Peek` and `PeekC` remain distinct.

All 96 public SYS routines have MIR6502 contracts on cartridge and
standalone. The inventory check matches all 91 provider reviews against
their selected implementations and checks the five original string and
block-memory contracts. Each entry has a bounded normal-return footprint for
a reviewed path. Precision depends on the selected entry, argument
bounds, device dispatch, and error continuation.

| Interface | Inputs / result | Fixed writes | Buffer effects / dependencies |
| --- | --- | --- | --- |
| SCompare | Two string pointers / signed word at `$A0/$A1` | `$A0–$A2`, `$A4–$A6` | Reads both length-prefixed strings; internal assembly call retained in body evidence. |
| SCopy | Destination/source pointers / void | `$A0–$A2` | Reads source length/payload; writes destination length/payload, at most 256 bytes. Reverse payload order; no memmove claim. |
| SCopyS | Destination/source pointers in A/X and Y/`$A3`, inclusive byte bounds at `$A4/$A5` / void | `$A0–$A5` | Reads the source length and clamps the end to it. Writes the destination length, including for an empty slice, and copies the selected payload in reverse through `SCopy+10`. |
| SAssign | Same ABI as `SCopyS` / void | `$A0–$A2`, `$A4–$A6` | Reads the source length, takes at most that many source bytes, and copies in reverse into the selected destination slice through `SCopy+14`. A nonempty copy can update the destination length. |
| ValB, ValC, ValI | String pointer in A/X / BYTE at `$A0` or CARD/INT at `$A0/$A1` | `$A0–$A5` and a temporary stack byte for a proven source span outside cartridge bank controls | The shared parser reads an indexed 256-byte window. The standalone `ValB` and `ValC` labels pass A/X directly to `ValI`. |
| StrB, StrC, StrI | BYTE value and destination in A and X/Y, or word value and destination in A/X and Y/`$A3` / void | Wrapper scratch, hardware stack, FPP workspace, and up to 4, 6, or 7 bytes at a proven destination | `CToStr` calls IFP (`$D9AA`) and FASC (`$D8E6`) and stages a counted magnitude at `$0550`. The destination bound includes its length byte and the possible `StrI` sign. [FPP workspace audit](Action_2027/ATARI_FPP_ORACLE.md#sys-integer-string-formatting) |
| StrLC, StrLI | LONGCARD or LONGINT followed by a string pointer / void | Selected native scratch and arithmetic helper writes, plus up to 11 or 12 bytes at a proven destination | Both providers use the same Action! formatter. The destination bound includes the length byte and the possible sign. |
| ValLC, ValLI | String pointer in A/X / four result bytes at `$A0–$A3` on return | Selected native scratch, private storage and result lanes | Reads at most 256 bytes including the source length. Invalid input and overflow enter provider-specific error shims that stop even if the handler returns. |
| ValR | Counted string pointer in A/X, REAL destination pointer in Y/`$A3` / void | Selected native scratch, hardware stack, FPP workspace and six bytes at the proven destination | Reads at most 256 bytes including the length. Both providers select `SysValR`, which copies the payload into a private NUL-terminated buffer, calls AFP at `$D800`, and copies FR0 to the destination. |
| StrR | REAL source pointer in A/X, counted destination pointer in Y/`$A3` / void | Selected native scratch, hardware stack, FPP workspace and up to 17 destination bytes for a proven normalized REAL | Both providers select `SysStrR`. It copies six bytes to FR0, calls FASC at `$D8E6`, clears the final character's high bit and writes the length. |
| REAL I/O | REAL pointer in A/X, or explicit channel in A and pointer in X/Y / void | Selected converter and CIO scratch with the fixed exiting error vector | Output requires a proven normalized six-byte source. Input writes six bytes to a proven RAM destination. The provider owns the counted text buffer. |
| LONGCARD and LONGINT I/O | Four value bytes for output, optional channel / four result bytes for input | Selected converter, private text storage and CIO scratch with the fixed exiting error vector | The reviewed providers keep the text buffer private. Scalar input returns through the four public result lanes. |
| Zero | Destination pointer, word count / void | `$A0–$A4` | Destination writes; falls through into SetBlock. |
| SetBlock | Destination pointer, word count, byte value / void | `$A0–$A3` | Destination writes, dynamic extent. |
| MoveBlock | Destination/source pointers, word count / void | `$A0–$A3`, `$A5` | Reads source and writes destination, dynamic extent; forward copy. |
| Position | Word column in A/X, byte row in Y / void | `$54–$56`, `$5A–$5C` | Includes the `Pos1` fallthrough. |
| SetColor | Register, hue, luminance in A/X/Y / void | For proven register 0–4, `$A0`, `$A2`, selected color shadow and hardware register | Y survives. Other register values retain conservative writes. |
| Plot | Word column in A/X, byte row in Y / void | Coordinate bytes `$54–$56`, wrapper scratch `$A0/$A1/$A4`, plus any returning error-handler writes | Reads COLOR at `$02FD` and sends it as a single byte through `PutD` on channel 6. |
| Locate | Word column in A/X, byte row in Y / BYTE at `$A0` on success | Fixed exiting error vector, position shadows and GetD scratch and result | Reviewed `Position` call and channel 6 `GetD`. An open error continuation prevents a guaranteed result definition. |
| DrawTo, Fill | Word column in A/X, byte row in Y / void | Fixed exiting error vector, coordinate and COLOR staging and XIO scratch | Shared `GrIO` setup reads COLOR and writes `$02FB`. The reviewed entries reach XIO `$11` and `$12` respectively. |
| Graphics | Byte mode in A / void | Fixed exiting error vector, Close/Open scratch, display allocation variables, and the standalone filename page | Reviewed editor and screen close/open sequence. For S:, mode supplies AUX2 and `(mode & $30) XOR $1C` supplies AUX1. A successful stock display open defines `SAVMSC` for every mode. |
| PutD, GetD | Channel in A, put character in X / GetD character at `$A0` on success | Wrapper scratch and any returning error handler | Shared `CCIO` sets a zero IOCB length and commands `$0B` and `$07`. It stages the accumulator in `$A0` before status handling. |
| Put, PutE, PutDE | Put takes the character in A. Put and PutE use the current channel. PutDE takes the channel in A. | Wrapper scratch and any returning error handler | Shared `CCIO` sends a single byte with command `$0B`. PutE and PutDE supply `$9B`. |
| Print, PrintD | Counted string. Print uses the current channel. PrintD takes an explicit channel. | `$A3`, `$A5`, `$A6`, plus `$A1` for Print and any returning handler writes | `Output` reads the count and sends the payload with command `$0B`. An empty string skips CIO. |
| PrintE, PrintDE | Same arguments as Print and PrintD, respectively. | `$A3`, `$A5`, `$A6`, plus `$A1` for PrintE and any returning handler writes | `Prt` uses command `$09` for the counted payload. If `XIOstr` returns with Z set, including when the payload is empty, it dispatches `$0B` with `$9B` in A. Status is checked after the last transfer. |
| PrintC, PrintCE | CARD in A/X on the current channel / void | Wrapper scratch, selected formatter workspace, and writes by any returning error handler | The default `CToStr` uses IFP and FASC and reserves `$D4–$FF`. With `--integer-card-output`, the MIR6502 formatter uses packed BCD doubling in `$A0–$A4`. Both write counted digits at `$0550`. `PrintCE` sends a separate EOL via `PutE`. [FPP workspace audit](Action_2027/ATARI_FPP_ORACLE.md#sys-integer-string-formatting) |
| PrintB, PrintI and their E, D, DE variants, PrintCD, PrintCDE | Value on the current channel, or channel in A followed by the value / void | Fixed exiting error vector, formatter and CIO scratch | `CToStr` stages a counted unsigned magnitude at `$0550`. Negative INT values send `-` first on a separate character transfer. The E variants send a separate `$9B` after the digits return. The character and counted payload transfers use `$0B`. |
| Close | Channel in A / void | Wrapper scratch `$A3`, `$A5`, `$A6`, plus returning handler writes | Command `$0C` uses the IOCB descriptor. [VM fixture](../fixtures/runtime/resident_close_homes.act) |
| PrintH, PrintF | Word in A/X, or a format pointer followed by up to five words / void | With the fixed exiting error vector, PrintH and literal PrintF formats using `%C`, `%H`, `%I`, `%U`, `%E`, `%%` and bounded `%S` operands have bounded scratch and status writes. | The linked argument-copy loop reads `$A3–$AF`. PrintF writes its staging area at `$05F0–$05FD`. The proof checks the format length and supplied words. A `%S` operand must have a bounded read span and precede decimal conversions whose conservative workspace overlaps the staged arguments. |
| Open | Channel in A, counted filename in X/Y, mode and auxiliary bytes in `$A3/$A4` / void | Bounded for a literal filename, a channel in 0–7, an established filename workspace and the fixed exiting error vector | Command `$03`. Open copies the filename through the pointer at `$9B/$9C` on cartridge and into `$0500` on standalone. Cartridge Graphics calls the internal open entry. |
| XIO | Command in Y, AUX bytes in `$A3/$A4`, counted string pointer in `$A5/$A6` / void | Bounded for an empty literal, which skips dispatch, with the fixed exiting error vector | A zero AUX1 keeps the IOCB auxiliary bytes. A zero string length skips CIOV. DrawTo and Fill reach this path with commands `$11` and `$12`. |
| InputD, InputMD, InputSD, InputS | Counted destination and channel. InputMD also takes a byte maximum. InputS reads the current channel. | Bounded for a numeric RAM destination with room for the header and maximum payload, with the fixed exiting error vector | GET RECORD `$05` targets the payload at destination plus one. The maximum comes from the destination header, the `InputMD` argument, or 255 for `InputSD` and `InputS`. A zero maximum skips CIOV. `InS` saves the low returned count minus one, with zero kept as zero, before status handling. |
| InputB, InputC, InputI, InputBD, InputCD, InputID | Current channel or explicit channel in A. BYTE result at `$A0`, CARD and INT results at `$A0/$A1` on success. | `$A0–$A6`, the record at `$0550–$0563`, temporary stack bytes, and writes by any returning handler | A GET RECORD through `InputD` requests up to 19 bytes at `$0551`. After status handling, the parser reloads the fixed pointer at `$0550` and can read a 256-byte window. The linked aliases pass the original argument registers through without inline parameter stores. |
| Note, Point | Channel in A. Note takes pointers to a CARD sector and a BYTE offset. Point takes those values directly. | Bounded with the fixed exiting error vector and, for Note, ordinary numeric RAM destinations for both results | `Note` (`$26`) copies AUX5 to the byte destination, then AUX3/AUX4 to the word destination after successful status handling. `Point` (`$25`) fills AUX3–AUX5 before dispatch. |
| Paddle, Stick, STrig | Port in A / byte in A and `$A0` | `$A0` | Reads paddle shadow bytes, PIA ports or GTIA triggers respectively. Hardware reads retain their ordering. |
| PTrig | Proven port 0–7 in A / byte in A and `$A0` | `$A0` | PIA read and indexed read of the in-body mask table. Unproven ports retain conservative effects because high bytes can index past the table. |
| Rand | Limit in A / byte at `$A0` | `$A0` for proven zero. A nonzero or unproven limit also allows the union of the reviewed `MultI` scratch ranges. | Reads POKEY RANDOM at `$D20A`. A zero limit bypasses multiplication. |
| Sound | Proven voice 0–3 in A, pitch in X, distortion in Y and volume at `$A3` / void | `$A2` and the voice's two POKEY registers | An unproven voice retains the error continuation and conservative effects. |
| SndRst | No arguments / void | `$0232`, `$D200–$D208`, `$D20F` | Reads the serial-control shadow at `$0232` and resets POKEY audio state. |
| Peek, PeekC | Numeric address in A/X / BYTE at `$A0` or CARD at `$A0/$A1` | `$A0–$A3` for a proven address outside cartridge bank controls | Both entries read two bytes, including the wrapped second address. A known observation protects both bytes against home relocation. |
| Poke, PokeC | Numeric address in A/X and low value in Y. PokeC also takes the high byte at `$A3`. | `$A0/$A1` and one or two proven destination bytes | Qualified writes stay below the image and outside the stack and hardware. PokeC at `$A0` or `$A1` can redirect its second store and retains conservative writes. |

These assembly entries consume the public ABI directly, including fifth/sixth
argument bytes. They do not acquire a synthesized SArgs prologue. An unknown
buffer extent stays uncertain independently of the finite scratch set. A
consumer without a combined representation retains an unknown footprint.

For named ZP homes, MIR6502 admits the 36 reviewed SYS CIO entries, the five
CIO-backed graphics calls, and `PrintF` and `PrintH` after checking the selected
provider, public signature, outgoing lanes and result. The allocator reserves
fixed entry bytes, including the cartridge filename pointer at `$9B/$9C` for
`Open` and the incoming editor AUX2 at `$A4` for `Graphics`. Explicit numeric
buffer ranges participate in the old and proposed home checks, including
addresses forwarded through an Action routine. A `PrintF` word can be consumed
by `%S`, so a numeric argument can exclude a 256-byte counted-string span.
A CIO buffer that can change cartridge banks or redirect a later descriptor
access keeps placement conservative. The Atari CIO device preserves application zero page (`$80–$FF`) on return.
Across a single-character transfer, `Close` or the counted-string output
wrappers, source homes may use those bytes outside the wrapper scratch and the
inputs and writes of a returning error handler. An exiting inherited handler
contributes no returning writes. A root declaration of
`;@actionc error-vector default` supplies that fact across opaque code.
Generic XEX builds can inherit a returning handler from their loader. A value initialized after the call can occupy other ZP bytes.
[Entry contracts](../src/mir6502/runtime_contracts/library/cio.rs) · [Open and PutE fixture](../fixtures/runtime/resident_cio_homes.act) · [Graphics fixture](../fixtures/runtime/resident_graphics_modes.act)

A direct `Error` or `Break` inherits the selected handler's return behavior.
MIR6502 can prove an exiting launch handler still applies, or resolve a
program-installed `@routine` and project its bounded ZP reads and writes onto
the caller's private homes. `Panic` always stops after dispatch. Unknown
vector writes keep the error-handler effects open.
[Error handler contract](ATARI_RUNTIME_ERRORS.md#error-handlers-and-zero-page-homes)

### Calls nested in Action routines

Source-home analysis uses the selected SYS provider and the actual MIR call
site at each depth. Entry requirements and returning writes are independent.
An unresolved destination or format can leave the entry valid while blocking
placement across the call. A known returning callback contributes its bounded
entry reads and writes. The source-home proof grants no deletion or motion
facts about the terminal path.

| Contract family | Evidence used for nested source homes |
| --- | --- |
| Graphics, character I/O, and Close | Selected ABI and wrapper scratch, with the reviewed graphics workspace below the loaded image. Simple CIO also supports a proven exiting launch handler or a bounded returning handler. |
| File, record, counted, and formatted I/O | Existing destination, device, argument, literal-format and continuation guards at the reached site. A record destination or Note result pointer copied from an incoming word can carry its RAM bound to the enclosing call. |
| Integer, LONGCARD, LONGINT, and REAL I/O | Selected formatter or parser, runtime scratch, argument guards, and the required error continuation. Legacy CARD output can still exclude the entire SArgs pool. |
| Memory, string, hardware, and decimal conversions | The common invocation facts and the argument or layout checks for the selected operation. |
| Error, Break, and Panic | The selected dispatch and handler. Terminal reporters can still observe program state before exiting. |

Unknown arguments and forwarded values whose guards cannot be established
keep the corresponding footprint open. Final verification rechecks the
selected calls and both storage layouts.
[Composition plan](archive/implementation-plans/mir6502/MIR6502_SYS_CALL_COMPOSITION_IMPLEMENTATION_PLAN.md) ·
[Shared residence queries](../src/mir6502/runtime_contracts/library/residence.rs)

A focused MIR6502 caller keeps a live byte in ZP across `Sound` with a
proven voice. The dynamic and out-of-range controls use inline storage.
Before/after MIR6502 builds at origin `$3000` produced byte-identical
images for the three toolkit callers on cartridge and standalone.
[SORT.DM1](../samples/toolkit/modern/SORT.DM1) ·
[PMG.DM2](../samples/toolkit/modern/PMG.DM2) ·
[MUSIC.DEM](../samples/toolkit/modern/MUSIC.DEM)

The stock Atari Display Handler allocates screen data downward from
`RAMTOP` (`$006A`, an exclusive page ceiling) and checks `APPMHI`
(`$000E–$000F`) as the application limit. A successful open establishes
`APPMHI <= SAVMSC < RAMTOP * 256`. `MEMLO` (`$02E7–$02E8`)
describes the low boundary of free application memory. A loader that mirrors
its low boundary into `APPMHI` also establishes the corresponding
`MEMLO` lower bound on the display. `MEMTOP` (`$02E5–$02E6`) is
updated to the free-memory boundary below the display.
[Atari Operating System User’s Manual, sections 5 and 10 and appendix L](https://bitsavers.trailing-edge.com/pdf/atari/400_800/CO16555_Atari_Home_Computer_Technical_Reference_Notes_1982.pdf) ·
[Bundled AltirraOS screen handler](https://github.com/atari800/atari800/blob/bbe287d6d2c233bc8bad92ed2b2637f6a3859eb6/emuos/src/screen.s#L343-L425)

MIR6502 records the allocation inputs and the two words written on return
for both Graphics providers, including dynamic modes. A consumer of the
address relation must establish stock display handlers and track the values
until the `SAVMSC` load.
[Graphics return contract](../src/mir6502/runtime_contracts/library/graphics.rs)

In standalone MIR6502, the reviewed `Peek` label falls through directly to
`PeekC` with the address in A/X. Building Lipsum at `$3000` reduced the
standalone XEX from 902 to 894 bytes by removing two parameter stores and
their inline storage. The cartridge build was byte-identical at 453 bytes.
The computed addresses in the glyph loop retain conservative effects, and
both builds have the same source ZP homes.
[Lipsum caller](../samples/benchmarks/bench/lipsum.act#L19)

`SCopyS` and `SAssign` use finite footprints when both buffer addresses and
slice bounds are proven at the call. The bounds account for the length byte
and the original reverse-copy behavior on overlapping buffers. Possible
destination bytes must be below the loaded image and outside the stack,
hardware and pointer scratch. Possible source reads must avoid cartridge
bank controls.

With a proven destination, the focused callers keep a live byte in ZP across
`StrB` and `StrC`. `StrI` has a finite footprint too. Its outgoing pointer
uses `$A3`, its signed path can write `$A0–$A2`, and the documented FPP
workspace covers the ordinary `$E0–$EF` pool. A byte live across that call
therefore still falls back to inline storage with the current pool.
The standalone link manifest retains the preceding `StrC` entry for the
positive `StrI` branch, including when the program only calls `StrI`.

On both providers, `PrintIE` and `PrintIDE` save the selected channel before
writing the minus sign. The VM rejects that single-character write for
`-32768` with CIO status `$82`. The returning handler changes `DEVICE` from
2 to 4. `PrintIE` then writes `32768` to the original channel 2 and sends
the ATASCII EOL (`$9B`) to channel 4. `PrintIDE(3,-32768)` writes the five
digits and the EOL to channel 3 in that order.
[Signed integer output error fixture](../fixtures/runtime/signed_integer_output_error.act)

The wide decimal reviews bind the compiler-owned source separately from the
generated link manifest. MIR6502 uses the reviewed buffer extent at a proven
RAM address from `$0600` to below the loaded image and the hardware range. It
collects physical writes from the selected native body, SArgs capture, and
selected arithmetic helper contracts. The two formatters admit a live caller
byte in ZP on both providers. The parser's returning proof checks its four
physical result stores and retains the exact opaque error shim. The focused
parser callers still keep the live byte inline. The result uses `$A0–$A3`,
and the selected parser's scratch and homes cover `$E0–$EF`. Full effects still
include the error handler and its observations. [Provider sources](../embedded/runtime/SYSLONG.ACT) · [Cartridge error shim](../embedded/runtime/SYSLONGC.ACT#L13)

`InputLC` and `InputLI` read from `DEVICE`. Their explicit-channel forms,
`InputLCD` and `InputLID`, pass the supplied channel to `InputMD`. On both
providers each wrapper requests a 255-byte record. After a returning CIO
error, the wrapper checks the last byte transferred. An ATASCII EOL (`$9B`)
lets it parse the counted digits. A partial record without EOL raises error
104, and the caller's result stays untouched even when that handler returns.
The fixed exiting error path lets the compiler combine the CIO transfer with
the checked parser. The parser can still use every byte of the home pool.
[Wide input error fixture](../fixtures/runtime/long_integer_input_error.act)

`PrintLCE`, `PrintLIE`, `PrintLCDE` and `PrintLIDE` write the decimal
text and the ATASCII EOL (`$9B`) in separate CIO requests. On both providers,
if the digit write fails and the error handler changes `DEVICE` before
returning, `PrintLCE` and `PrintLIE` send EOL to the new current channel.
`PrintLCDE` and `PrintLIDE` send EOL to the original explicit channel. The VM
checks the failed transfer's channel and digits and the single EOL byte
delivered after the handler returns.
[Wide output error fixture](../fixtures/runtime/long_integer_output_error.act)

For `ValR`, MIR6502 requires both complete buffer spans in ordinary RAM from
`$0600` to below the loaded image and hardware. It checks the selected AFP call
and reserves the wrapper's physical writes, the hardware stack, and the FPP
windows at `$00D4–$00FF` and `$057E–$05FF`. With these proofs, a live caller
byte can stay in zero page. The VM fixture exercises a 255-character payload,
both bytes bordering the six-byte result, and a caller byte live across the call.
[Provider source](../embedded/runtime/SYSREAL.ACT#L31) ·
[REAL VM fixture](../fixtures/runtime/native_real_library.act)

For `StrR`, MIR6502 recognizes a complete copy or negation of an immutable,
normalized six-byte literal in the same block. Only register argument setup
and disjoint outgoing zero-page stores may intervene. Both spans must fit
in unbanked RAM at `$0600–$3FFF`, below the loaded image and disjoint from
the selected implementation's scratch. A changed FASC target invalidates
the call contract. An unknown value behind an otherwise known source
pointer keeps the formatter's effects open. [FASC bounds and OS-B exception](Action_2027/ATARI_FPP_ORACLE.md#fasc-and-transcendental-vectors)

The four REAL output wrappers format into a local `STRING text(20)`.
On ActionCart, `PrintR` and `PrintRE` use the current channel through
`Print` and `PrintE`. The latter sends PUT RECORD (`$09`), with the
reviewed conditional EOL continuation. Standalone sends the digits on
channel zero through `PrintD` (`$0B`) and `PrintRE` then sends a separate
`$9B` via `PutDE`. On both providers `PrintRD` uses the explicit channel
and `PrintRDE` follows that transfer with `PutDE`. The VM case distinguishes
channel zero, current channel two and explicit channel three. With a
proven normalized REAL and the fixed exiting error vector, the return
footprint combines FASC, native scratch and the selected CIO route.
[Cartridge wrappers](../embedded/runtime/SYSREALC.ACT#L15) · [Standalone wrappers](../embedded/runtime/SYSREAL.ACT#L49) · [CIO fixture](../fixtures/runtime/resident_numeric_output.act)

When a nonempty ActionCart `PrintRE` record write returns CIO status `$82`,
the zero flag is clear. `Prt` skips its fallback EOL before `ChkErr`
invokes the error handler. If the handler changes `DEVICE` and returns,
there is no subsequent write. With the same error and handler, standalone
`PrintRE` sends one `$9B` byte to channel zero, and `PrintRDE` on both
providers sends it to the original explicit channel.
[REAL output error fixture](../fixtures/runtime/real_output_error.act)

Both REAL input wrappers issue GET RECORD (`$05`) before calling `SysValR`.
On ActionCart, `InputR` reads `DEVICE` through `InputS`. Its 256-byte local
string holds the length byte and a transfer of up to 255 bytes. Standalone
`InputR` reads channel zero through `InputMD`. Both `InputRD` implementations
pass the explicit channel to `InputMD`. Each `InputMD` call requests 126 bytes
into a 127-byte local string.

The input routine sets the string length to the low returned count minus one
when the count is positive. It does this before invoking the error handler.
If the handler returns after a partial read, `SysValR` parses that counted
payload and writes the six-byte REAL. For example, when CIO returns the six
bytes `-7.258` without EOL, both wrappers parse `-7.25`. The VM checks the
destination and both guard bytes for short records, full transfers and
returning errors on the default and explicit channels. When the default
handler exits, the return proof combines the selected converter, CIO staging
and the six-byte destination bound.
[Cartridge input](../embedded/runtime/SYSREALC.ACT#L43) · [Standalone input](../embedded/runtime/SYSREAL.ACT#L79) · [REAL input fixture](../fixtures/runtime/resident_real_input.act)

## Remaining public-library coverage

The [implementation plan](6502_STANDARD_LIBRARY_CONTRACTS_IMPLEMENTATION_PLAN.md)
starts with the seven public graphics routines, in four slices on both providers.
The [CIO phase](6502_SYS_CIO_CONTRACTS_IMPLEMENTATION_PLAN.md) follows their
shared `PutD`, `GetD`, `Close`, `Open` and `XIO` dependencies.

| Interfaces | Missing returning proof components |
| --- | --- |
| SCopyS, SAssign with unproven operands | Numeric buffer addresses and bounds at the call site. |
| ValB, ValC, ValI with an unproven source | An address proof that excludes cartridge bank controls from the indexed read window. |
| StrB, StrC, StrI with an unproven destination | A numeric span below the loaded image and the hardware range, disjoint from the pointer, stack, staging, and FPP workspace. |
| StrLC, StrLI, ValLC, ValLI with unproven buffers | A proven ordinary RAM span disjoint from the selected implementation and its scratch. |
| LONGCARD/LONGINT I/O with a potentially returning handler | The handler can affect later transfers or record parsing. |
| ValR with an unproven buffer | Both the 256-byte source span and the six-byte destination span must be proven disjoint from implementation scratch. |
| StrR with unproven operands | A normalized packed source and both ordinary RAM spans. A malformed OS-B result can leave the wrapper's copy unterminated. |
| PrintR, PrintRE, PrintRD, PrintRDE with an unproven source or handler | The source must be a proven normalized packed REAL, and later transfers require an exiting error path. |
| InputR, InputRD with an unproven destination or handler | A six-byte ordinary RAM span and an exiting error path are required. |
| Peek, PeekC, Poke, PokeC with computed addresses | A numeric address proof at the call site. |
| Sound with an unproven voice | Effects of a returning error handler. |
| Locate, DrawTo, Fill, Graphics with a potentially returning handler | The handler can modify caller homes and the state used by a subsequent transfer. |
| Open and XIO with unproven operands | The filename workspace or dispatched XIO command and its device-specific effects. |
| Open, XIO, InputD, InputMD, InputSD, InputS, Note, Point with a potentially returning handler | The handler can affect the continuation or caller homes. Record input and Note also need a proven destination span. |
| Numeric output with a potentially returning handler | A handler that resumes after a failed sign or digits transfer can modify scratch that a later transfer uses. |
| Break, Error, Panic | Unknown installations keep returning effects open. A stable program-installed handler can supply exact reads and writes. The verified Panic guard always stops. |

Ordinary Action wrappers use the existing acyclic analysis when all their
boundaries are supported. The inventory grants no blanket contract to a name,
module, or native wrapper. Finite observations alone do not guarantee profitable
ZP placement; caller eligibility, exposed objects, scratch/setup interference,
layout checks and the final cost guard still apply.

Parameterized native wrappers with buffer writes need their argument-relative
effects substituted at the caller. A destination span overlapping
implementation scratch can modify the helper's pointer or count and leaves its
returning writes unknown.
