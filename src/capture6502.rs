//! Modern Action! argument capture on the Atari 6502.
//! Both emitters supply the final RTS. The caller has already placed the
//! remaining lanes at $A3 onward. The 6502 ABI requires binary arithmetic.

pub(crate) const COPY_BODY: &[u8] = &[
    0x85, 0xA0, 0x86, 0xA1, 0x84, 0xA2, // save A, X, Y
    0x18, 0x68, 0x85, 0x84,             // CLC / PLA / STA $84
    0x69, 3, 0xA8,                      // ADC #3 / TAY
    0x68, 0x85, 0x85, 0x69, 0,          // PLA / STA $85 / ADC #0
    0x48, 0x98, 0x48,                   // push adjusted return address
    0xA0, 1,                            // descriptor begins at return + 1
    0xB1, 0x84, 0x85, 0x82, 0xC8,       // destination low
    0xB1, 0x84, 0x85, 0x83, 0xC8,       // destination high
    0xB1, 0x84, 0xA8,                   // last index
    0xB9, 0xA0, 0, 0x91, 0x82,          // LDA $00A0,Y / STA ($82),Y
    0x88, 0x10, 0xF8,                   // DEY / BPL back to LDA
];
