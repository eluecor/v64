#![allow(dead_code, static_mut_refs)]

/// Intel HD Audio (ICH6 HDA, PCI `0x040300`, MMIO BAR0).
pub struct HdaStream {
    pub ctl: u32,
    pub lpib: u32,
    pub cbl: u32,
    pub lvi: u16,
    pub fmt: u16,
    pub bdpl: u32,
    pub bdpu: u32,
}

impl HdaStream {
    pub const fn new() -> Self {
        Self {
            ctl: 0,
            lpib: 0,
            cbl: 0,
            lvi: 0,
            fmt: 0,
            bdpl: 0,
            bdpu: 0,
        }
    }
}

pub struct HdaState {
    pub gctl: u32,
    pub wakeen: u16,
    pub statests: u16,
    pub intctl: u32,
    pub intsts: u32,
    pub corblbase: u32,
    pub corbubase: u32,
    pub corbwp: u16,
    pub corbrp: u16,
    pub corbctl: u8,
    pub corbsts: u8,
    pub corbsize: u8,
    pub rirblbase: u32,
    pub rirbubase: u32,
    pub rirbwp: u16,
    pub rintcnt: u16,
    pub rirbctl: u8,
    pub rirbsts: u8,
    pub rirbsize: u8,
    pub icw: u32,
    pub irr: u32,
    pub ics: u16,
    pub out_stream: HdaStream,
    pub in_stream: HdaStream,
}

impl HdaState {
    pub const fn new() -> Self {
        Self {
            gctl: 0,
            wakeen: 0,
            statests: 0x0001, // Codec 0 present
            intctl: 0,
            intsts: 0,
            corblbase: 0,
            corbubase: 0,
            corbwp: 0,
            corbrp: 0,
            corbctl: 0,
            corbsts: 0,
            corbsize: 0x42, // 256 entries
            rirblbase: 0,
            rirbubase: 0,
            rirbwp: 0,
            rintcnt: 0,
            rirbctl: 0,
            rirbsts: 0,
            rirbsize: 0x42, // 256 entries
            icw: 0,
            irr: 0,
            ics: 0,
            out_stream: HdaStream::new(),
            in_stream: HdaStream::new(),
        }
    }
}

pub static mut HDA: HdaState = HdaState::new();

fn codec_eval_verb(cmd: u32) -> u32 {
    let nid = (cmd >> 20) & 0x7F;
    let verb = (cmd >> 8) & 0xFFF;
    let param = cmd & 0xFF;
    let verb_short = (cmd >> 16) & 0xF;
    let payload16 = cmd & 0xFFFF;

    match (verb, verb_short) {
        (0xF00, _) => match param {
            0x00 => 0x1AF4_0022, // Vendor/Device ID
            0x02 => 0x0001_0000, // Revision 1.0
            0x04 => if nid == 0 { 0x0001_0001 } else if nid == 1 { 0x0002_0004 } else { 0 }, // Subnodes
            0x05 => 0x0000_0001, // Audio Function Group
            0x08 => 0x0000_0001, // AFG Caps
            0x09 => match nid {
                2 => 0x000D_0401, // Audio Output (DAC)
                3 => 0x0040_0181, // Pin Complex (Line Out)
                4 => 0x001D_0401, // Audio Input (ADC)
                5 => 0x0040_0081, // Pin Complex (Mic In)
                _ => 0,
            },
            0x0A => 0x000E_07FF, // Supported PCM sizes/rates (16/24/32bit, 44.1/48/96kHz)
            0x0B => 0x0000_0001, // PCM format supported
            0x0C => 0x0000_0010, // Pin Caps: Output capable
            0x0D | 0x12 => 0x0000_0000, // Amp caps
            0x0E => 0x0000_0001, // Connection list len = 1
            _ => 0,
        },
        (0xF02, _) => 0x0000_0002, // Connection list entry -> NID 2
        (0xF05, _) => 0x0000_0000, // Power state D0
        (0xF06, _) => 0x0000_0010, // Stream/Channel
        (0xF07, _) => 0x0000_0040, // Pin Widget Control: Out Enable
        (0xF09, _) => 0x8000_0000, // Pin Sense: Presence Detect = 1
        (0xF1C, _) => 0x0101_4010, // Config Default: Line Out Green Jack
        (0xF20, _) => 0x0000_0000, // Subsystem ID
        (_, 0x2) | (_, 0xA) | (_, 0x3) | (_, 0x7) => payload16 & 0, // Set format/amp/stream
        _ => 0,
    }
}

unsafe fn push_rirb(resp: u32) -> bool {
    let mem = crate::cpu::memory::mem8;
    if mem.is_null() || HDA.rirblbase == 0 {
        return false;
    }
    let next_wp = (HDA.rirbwp + 1) & 0xFF;
    let addr = (HDA.rirblbase as usize) + (next_wp as usize) * 8;
    core::ptr::write_unaligned(mem.add(addr) as *mut u32, resp);
    core::ptr::write_unaligned(mem.add(addr + 4) as *mut u32, 0);
    HDA.rirbwp = next_wp;
    HDA.rirbsts |= 1;
    HDA.intsts |= 1 << 30; // CIS
    (HDA.rirbctl & 1) != 0 && (HDA.intctl & (1 << 30)) != 0 && (HDA.intctl & (1 << 31)) != 0
}

pub unsafe fn hda_mmio_read32(off: u32) -> u32 {
    match off {
        0x00 => 0x4401_0001 | (1 << 12) | (1 << 8), // GCAP: 1 OSS, 1 ISS, 64OK | VMIN=0 VMAJ=1
        0x08 => HDA.gctl,
        0x0C => ((HDA.statests as u32) << 16) | (HDA.wakeen as u32),
        0x20 => HDA.intctl,
        0x24 => HDA.intsts,
        0x40 => HDA.corblbase,
        0x44 => HDA.corbubase,
        0x48 => ((HDA.corbrp as u32) << 16) | (HDA.corbwp as u32),
        0x4C => ((HDA.corbsize as u32) << 16) | ((HDA.corbsts as u32) << 8) | (HDA.corbctl as u32),
        0x50 => HDA.rirblbase,
        0x54 => HDA.rirbubase,
        0x58 => ((HDA.rintcnt as u32) << 16) | (HDA.rirbwp as u32),
        0x5C => ((HDA.rirbsize as u32) << 16) | ((HDA.rirbsts as u32) << 8) | (HDA.rirbctl as u32),
        0x60 => HDA.icw,
        0x64 => HDA.irr,
        0x68 => HDA.ics as u32,
        0x80 => HDA.in_stream.ctl,
        0x84 => HDA.in_stream.lpib,
        0x88 => HDA.in_stream.cbl,
        0x8C => ((HDA.in_stream.fmt as u32) << 16) | (HDA.in_stream.lvi as u32),
        0x98 => HDA.in_stream.bdpl,
        0x9C => HDA.in_stream.bdpu,
        0xA0 => HDA.out_stream.ctl,
        0xA4 => HDA.out_stream.lpib,
        0xA8 => HDA.out_stream.cbl,
        0xAC => ((HDA.out_stream.fmt as u32) << 16) | (HDA.out_stream.lvi as u32),
        0xB8 => HDA.out_stream.bdpl,
        0xBC => HDA.out_stream.bdpu,
        _ => 0,
    }
}

pub unsafe fn hda_mmio_write32(off: u32, val: u32) -> bool {
    let mut raise_irq = false;
    match off {
        0x08 => {
            if (val & 1) == 0 {
                HDA.gctl = 0;
                HDA.corbwp = 0;
                HDA.corbrp = 0;
                HDA.rirbwp = 0;
                HDA.statests = 0x0001;
            }
            else {
                HDA.gctl = val;
                HDA.statests = 0x0001;
            }
        },
        0x0C => {
            HDA.wakeen = val as u16;
            HDA.statests &= !((val >> 16) as u16);
        },
        0x20 => HDA.intctl = val,
        0x24 => HDA.intsts &= !val,
        0x40 => HDA.corblbase = val & !0x7F,
        0x44 => HDA.corbubase = val,
        0x48 => {
            HDA.corbwp = (val as u16) & 0xFF;
            if ((val >> 16) & 0x8000) != 0 {
                HDA.corbrp = 0;
            }
            let mem = crate::cpu::memory::mem8;
            while HDA.corbrp != HDA.corbwp && !mem.is_null() && HDA.corblbase != 0 && (HDA.corbctl & 2) != 0 {
                HDA.corbrp = (HDA.corbrp + 1) & 0xFF;
                let cmd_addr = (HDA.corblbase as usize) + (HDA.corbrp as usize) * 4;
                let cmd = core::ptr::read_unaligned(mem.add(cmd_addr) as *const u32);
                let resp = codec_eval_verb(cmd);
                if push_rirb(resp) {
                    raise_irq = true;
                }
            }
        },
        0x4C => {
            HDA.corbctl = val as u8;
            HDA.corbsts &= !((val >> 8) as u8);
        },
        0x50 => HDA.rirblbase = val & !0x7F,
        0x54 => HDA.rirbubase = val,
        0x58 => {
            if (val & 0x8000) != 0 {
                HDA.rirbwp = 0;
            }
            HDA.rintcnt = (val >> 16) as u16;
        },
        0x5C => {
            HDA.rirbctl = val as u8;
            HDA.rirbsts &= !((val >> 8) as u8);
        },
        0x60 => HDA.icw = val,
        0x68 => {
            if (val & 1) != 0 {
                HDA.irr = codec_eval_verb(HDA.icw);
                HDA.ics = 0x0002; // IRV=1, ICB=0
            }
            else {
                HDA.ics &= !0x0002;
            }
        },
        0x80 => HDA.in_stream.ctl = val & 0x00FF_FFFF,
        0x88 => HDA.in_stream.cbl = val,
        0x8C => {
            HDA.in_stream.lvi = val as u16;
            HDA.in_stream.fmt = (val >> 16) as u16;
        },
        0x98 => HDA.in_stream.bdpl = val,
        0x9C => HDA.in_stream.bdpu = val,
        0xA0 => {
            HDA.out_stream.ctl = val & 0x00FF_FFFF;
            if (val & 1) != 0 {
                HDA.out_stream.ctl = 0;
                HDA.out_stream.lpib = 0;
            }
        },
        0xA8 => HDA.out_stream.cbl = val,
        0xAC => {
            HDA.out_stream.lvi = val as u16;
            HDA.out_stream.fmt = (val >> 16) as u16;
        },
        0xB8 => HDA.out_stream.bdpl = val,
        0xBC => HDA.out_stream.bdpu = val,
        _ => {},
    }
    raise_irq
}
