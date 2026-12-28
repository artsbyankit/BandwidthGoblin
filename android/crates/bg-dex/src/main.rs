//! Writes the app's `classes.dex`: the two classes Android insists on having as code, made here
//! from Rust instead of from Java source.
//!
//! - `Main` extends `NativeActivity` and only passes new intents on (`setIntent`), so a link
//!   shared while the app is open reaches the Rust side.
//! - `Service` extends `android.app.Service`; every method is `native`, bound to Rust with
//!   `RegisterNatives` when the app starts. It keeps downloads going with the screen off.
//!
//! `cargo run -p bg-dex -- path/to/classes.dex`

use std::collections::BTreeSet;

const PKG: &str = "Lio/github/artsbyankit/bandwidthgoblin/";
const ACC_PUBLIC: u32 = 0x1;
const ACC_NATIVE: u32 = 0x100;
const ACC_CONSTRUCTOR: u32 = 0x1_0000;

/// A method, defined here or only called.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct MRef {
    class: String,
    name: String,
    ret: String,
    params: Vec<String>,
}

fn mref(class: &str, name: &str, ret: &str, params: &[&str]) -> MRef {
    MRef { class: class.into(), name: name.into(), ret: ret.into(), params: params.iter().map(|s| s.to_string()).collect() }
}

enum Insn {
    /// invoke-direct / invoke-super / invoke-virtual with registers v0.. in order.
    Invoke { op: u8, method: MRef, regs: Vec<u8> },
    ReturnVoid,
}

struct Code {
    registers: u16,
    ins: u16,
    outs: u16,
    insns: Vec<Insn>,
}

struct Def {
    method: MRef,
    access: u32,
    code: Option<Code>,
}

struct Class {
    name: String,
    superclass: String,
    methods: Vec<Def>,
}

fn classes() -> Vec<Class> {
    let main = format!("{PKG}Main;");
    let service = format!("{PKG}Service;");
    let intent = "Landroid/content/Intent;";
    let native_activity = "Landroid/app/NativeActivity;";
    let svc = "Landroid/app/Service;";
    let ctor = |class: &str, sup: &str| Def {
        method: mref(class, "<init>", "V", &[]),
        access: ACC_PUBLIC | ACC_CONSTRUCTOR,
        code: Some(Code {
            registers: 1,
            ins: 1,
            outs: 1,
            insns: vec![Insn::Invoke { op: 0x70, method: mref(sup, "<init>", "V", &[]), regs: vec![0] }, Insn::ReturnVoid],
        }),
    };
    let native = |class: &str, name: &str, ret: &str, params: &[&str]| Def { method: mref(class, name, ret, params), access: ACC_PUBLIC | ACC_NATIVE, code: None };
    vec![
        Class {
            name: main.clone(),
            superclass: native_activity.into(),
            methods: vec![
                ctor(&main, native_activity),
                Def {
                    method: mref(&main, "onNewIntent", "V", &[intent]),
                    access: ACC_PUBLIC,
                    code: Some(Code {
                        registers: 2,
                        ins: 2,
                        outs: 2,
                        insns: vec![
                            Insn::Invoke { op: 0x6f, method: mref(native_activity, "onNewIntent", "V", &[intent]), regs: vec![0, 1] },
                            Insn::Invoke { op: 0x6e, method: mref("Landroid/app/Activity;", "setIntent", "V", &[intent]), regs: vec![0, 1] },
                            // Wakes the Rust side to draw, so the shared link shows at once.
                            Insn::Invoke { op: 0x6e, method: mref(&main, "newIntent", "V", &[]), regs: vec![0] },
                            Insn::ReturnVoid,
                        ],
                    }),
                },
                native(&main, "newIntent", "V", &[]),
                // A file picked for the app (a .torrent): passed to the Rust side.
                Def {
                    method: mref(&main, "onActivityResult", "V", &["I", "I", intent]),
                    access: ACC_PUBLIC,
                    code: Some(Code {
                        registers: 4,
                        ins: 4,
                        outs: 4,
                        insns: vec![
                            Insn::Invoke { op: 0x6f, method: mref(native_activity, "onActivityResult", "V", &["I", "I", intent]), regs: vec![0, 1, 2, 3] },
                            Insn::Invoke { op: 0x6e, method: mref(&main, "activityResult", "V", &["I", "I", intent]), regs: vec![0, 1, 2, 3] },
                            Insn::ReturnVoid,
                        ],
                    }),
                },
                native(&main, "activityResult", "V", &["I", "I", intent]),
                // Closing for good (swiped away): the Rust side may end the process first, as the
                // screen's loop never answers Android's wait for it (a "not responding" freeze).
                Def {
                    method: mref(&main, "onDestroy", "V", &[]),
                    access: ACC_PUBLIC,
                    code: Some(Code {
                        registers: 1,
                        ins: 1,
                        outs: 1,
                        insns: vec![
                            Insn::Invoke { op: 0x6e, method: mref(&main, "destroying", "V", &[]), regs: vec![0] },
                            Insn::Invoke { op: 0x6f, method: mref(native_activity, "onDestroy", "V", &[]), regs: vec![0] },
                            Insn::ReturnVoid,
                        ],
                    }),
                },
                native(&main, "destroying", "V", &[]),
            ],
        },
        Class {
            name: service.clone(),
            superclass: svc.into(),
            methods: vec![
                ctor(&service, svc),
                native(&service, "onCreate", "V", &[]),
                native(&service, "onStartCommand", "I", &[intent, "I", "I"]),
                native(&service, "onBind", "Landroid/os/IBinder;", &[intent]),
                native(&service, "onDestroy", "V", &[]),
                native(&service, "onTimeout", "V", &["I", "I"]),
            ],
        },
    ]
}

fn shorty_char(t: &str) -> char {
    match t.as_bytes()[0] {
        b'L' | b'[' => 'L',
        c => c as char,
    }
}

fn shorty(ret: &str, params: &[String]) -> String {
    std::iter::once(shorty_char(ret)).chain(params.iter().map(|p| shorty_char(p))).collect()
}

fn uleb(out: &mut Vec<u8>, mut v: u32) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

fn pad4(out: &mut Vec<u8>) {
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

fn put32(buf: &mut [u8], at: usize, v: u32) {
    buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

pub fn build() -> Vec<u8> {
    let classes = classes();
    // Every method named anywhere.
    let mut mrefs: BTreeSet<MRef> = BTreeSet::new();
    for c in &classes {
        for d in &c.methods {
            mrefs.insert(d.method.clone());
            for i in d.code.iter().flat_map(|c| &c.insns) {
                if let Insn::Invoke { method, .. } = i {
                    mrefs.insert(method.clone());
                }
            }
        }
    }
    let mut types: BTreeSet<String> = BTreeSet::new();
    for c in &classes {
        types.insert(c.name.clone());
        types.insert(c.superclass.clone());
    }
    for m in &mrefs {
        types.insert(m.class.clone());
        types.insert(m.ret.clone());
        types.extend(m.params.iter().cloned());
    }
    let mut strings: BTreeSet<String> = types.clone();
    for m in &mrefs {
        strings.insert(m.name.clone());
        strings.insert(shorty(&m.ret, &m.params));
    }
    // All ASCII, so byte order is the UTF-16 order the format asks for.
    let strings: Vec<String> = strings.into_iter().collect();
    let types: Vec<String> = types.into_iter().collect();
    let sidx = |s: &str| strings.iter().position(|x| x == s).unwrap() as u32;
    let tidx = |s: &str| types.iter().position(|x| x == s).unwrap() as u32;

    let mut protos: Vec<(String, Vec<String>)> = mrefs.iter().map(|m| (m.ret.clone(), m.params.clone())).collect();
    protos.sort_by_key(|(r, p)| (tidx(r), p.iter().map(|x| tidx(x)).collect::<Vec<_>>()));
    protos.dedup();
    let pidx = |r: &str, p: &[String]| protos.iter().position(|(a, b)| a == r && b == p).unwrap() as u32;

    let mut methods: Vec<MRef> = mrefs.into_iter().collect();
    methods.sort_by_key(|m| (tidx(&m.class), sidx(&m.name), pidx(&m.ret, &m.params)));
    let midx = |m: &MRef| methods.iter().position(|x| x == m).unwrap() as u32;

    let mut class_defs: Vec<&Class> = classes.iter().collect();
    class_defs.sort_by_key(|c| tidx(&c.name));

    // Layout: header, id tables, then data.
    let header = 0x70usize;
    let string_ids_off = header;
    let type_ids_off = string_ids_off + 4 * strings.len();
    let proto_ids_off = type_ids_off + 4 * types.len();
    let method_ids_off = proto_ids_off + 12 * protos.len();
    let class_defs_off = method_ids_off + 8 * methods.len();
    let data_off = class_defs_off + 32 * class_defs.len();

    let mut data: Vec<u8> = Vec::new();
    let at = |data: &Vec<u8>| (data_off + data.len()) as u32;

    // Code items.
    let code_off = at(&data);
    let mut code_count = 0u32;
    let mut code_at: Vec<(MRef, u32)> = Vec::new();
    for c in &class_defs {
        for d in &c.methods {
            if let Some(code) = &d.code {
                pad4(&mut data);
                code_at.push((d.method.clone(), at(&data)));
                code_count += 1;
                let mut insns: Vec<u16> = Vec::new();
                for i in &code.insns {
                    match i {
                        Insn::Invoke { op, method, regs } => {
                            let n = regs.len() as u16;
                            let r = |k: usize| regs.get(k).copied().unwrap_or(0) as u16;
                            insns.push(*op as u16 | (n << 12) | (r(4) << 8));
                            insns.push(midx(method) as u16);
                            insns.push(r(0) | (r(1) << 4) | (r(2) << 8) | (r(3) << 12));
                        }
                        Insn::ReturnVoid => insns.push(0x000e),
                    }
                }
                for v in [code.registers, code.ins, code.outs, 0] {
                    data.extend(v.to_le_bytes());
                }
                data.extend(0u32.to_le_bytes()); // debug_info_off
                data.extend((insns.len() as u32).to_le_bytes());
                for w in insns {
                    data.extend(w.to_le_bytes());
                }
            }
        }
    }

    // Type lists (parameters of each proto that has some).
    pad4(&mut data);
    let type_lists_off = at(&data);
    let mut type_list_count = 0u32;
    let mut params_at: Vec<u32> = Vec::new();
    for (_, p) in &protos {
        if p.is_empty() {
            params_at.push(0);
            continue;
        }
        pad4(&mut data);
        params_at.push(at(&data));
        type_list_count += 1;
        data.extend((p.len() as u32).to_le_bytes());
        for t in p {
            data.extend((tidx(t) as u16).to_le_bytes());
        }
    }

    // String data.
    let string_data_off = at(&data);
    let mut string_at: Vec<u32> = Vec::new();
    for s in &strings {
        string_at.push(at(&data));
        uleb(&mut data, s.len() as u32);
        data.extend(s.as_bytes());
        data.push(0);
    }

    // Class data.
    let class_data_off = at(&data);
    let mut class_data_at: Vec<u32> = Vec::new();
    for c in &class_defs {
        class_data_at.push(at(&data));
        let mut direct: Vec<&Def> = c.methods.iter().filter(|d| d.access & ACC_CONSTRUCTOR != 0).collect();
        let mut virt: Vec<&Def> = c.methods.iter().filter(|d| d.access & ACC_CONSTRUCTOR == 0).collect();
        direct.sort_by_key(|d| midx(&d.method));
        virt.sort_by_key(|d| midx(&d.method));
        uleb(&mut data, 0);
        uleb(&mut data, 0);
        uleb(&mut data, direct.len() as u32);
        uleb(&mut data, virt.len() as u32);
        for list in [direct, virt] {
            let mut prev = 0u32;
            for d in list {
                let i = midx(&d.method);
                uleb(&mut data, i - prev);
                prev = i;
                uleb(&mut data, d.access);
                let off = code_at.iter().find(|(m, _)| *m == d.method).map_or(0, |(_, o)| *o);
                uleb(&mut data, off);
            }
        }
    }

    // Map list.
    pad4(&mut data);
    let map_off = at(&data);
    let mut items: Vec<(u16, u32, u32)> = vec![
        (0x0000, 1, 0),
        (0x0001, strings.len() as u32, string_ids_off as u32),
        (0x0002, types.len() as u32, type_ids_off as u32),
        (0x0003, protos.len() as u32, proto_ids_off as u32),
        (0x0005, methods.len() as u32, method_ids_off as u32),
        (0x0006, class_defs.len() as u32, class_defs_off as u32),
        (0x2001, code_count, code_off),
    ];
    if type_list_count > 0 {
        items.push((0x1001, type_list_count, type_lists_off));
    }
    items.push((0x2002, strings.len() as u32, string_data_off));
    items.push((0x2000, class_defs.len() as u32, class_data_off));
    items.push((0x1000, 1, map_off));
    data.extend((items.len() as u32).to_le_bytes());
    for (t, n, o) in &items {
        data.extend(t.to_le_bytes());
        data.extend(0u16.to_le_bytes());
        data.extend(n.to_le_bytes());
        data.extend(o.to_le_bytes());
    }

    // Id tables.
    let mut out = vec![0u8; data_off];
    for (i, off) in string_at.iter().enumerate() {
        put32(&mut out, string_ids_off + 4 * i, *off);
    }
    for (i, t) in types.iter().enumerate() {
        put32(&mut out, type_ids_off + 4 * i, sidx(t));
    }
    for (i, (r, p)) in protos.iter().enumerate() {
        let o = proto_ids_off + 12 * i;
        put32(&mut out, o, sidx(&shorty(r, p)));
        put32(&mut out, o + 4, tidx(r));
        put32(&mut out, o + 8, params_at[i]);
    }
    for (i, m) in methods.iter().enumerate() {
        let o = method_ids_off + 8 * i;
        out[o..o + 2].copy_from_slice(&(tidx(&m.class) as u16).to_le_bytes());
        out[o + 2..o + 4].copy_from_slice(&(pidx(&m.ret, &m.params) as u16).to_le_bytes());
        put32(&mut out, o + 4, sidx(&m.name));
    }
    for (i, c) in class_defs.iter().enumerate() {
        let o = class_defs_off + 32 * i;
        put32(&mut out, o, tidx(&c.name));
        put32(&mut out, o + 4, ACC_PUBLIC);
        put32(&mut out, o + 8, tidx(&c.superclass));
        put32(&mut out, o + 12, 0);
        put32(&mut out, o + 16, u32::MAX); // no source file
        put32(&mut out, o + 20, 0);
        put32(&mut out, o + 24, class_data_at[i]);
        put32(&mut out, o + 28, 0);
    }
    out.extend(&data);

    // Header.
    let size = out.len() as u32;
    out[0..8].copy_from_slice(b"dex\n035\0");
    put32(&mut out, 32, size);
    put32(&mut out, 36, header as u32);
    put32(&mut out, 40, 0x1234_5678);
    put32(&mut out, 52, map_off);
    for (o, n, off) in [
        (56, strings.len(), string_ids_off),
        (64, types.len(), type_ids_off),
        (72, protos.len(), proto_ids_off),
        (80, 0, 0),
        (88, methods.len(), method_ids_off),
        (96, class_defs.len(), class_defs_off),
        (104, size as usize - data_off, data_off),
    ] {
        put32(&mut out, o, n as u32);
        put32(&mut out, o + 4, off as u32);
    }
    let sig = sha1(&out[32..]);
    out[12..32].copy_from_slice(&sig);
    let sum = adler32(&out[12..]);
    put32(&mut out, 8, sum);
    out
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend(bits.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[4 * i..4 * i + 4].try_into().unwrap());
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (i, x) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

fn main() {
    let path = std::env::args().nth(1).expect("usage: bg-dex <out.dex>");
    std::fs::write(&path, build()).expect("write classes.dex");
}

#[cfg(test)]
mod tests {
    #[test]
    fn sha1_known() {
        let h = super::sha1(b"abc");
        assert_eq!(h[..4], [0xa9, 0x99, 0x3e, 0x36]);
    }

    #[test]
    fn header_sizes_match() {
        let d = super::build();
        assert_eq!(&d[0..8], b"dex\n035\0");
        assert_eq!(u32::from_le_bytes(d[32..36].try_into().unwrap()) as usize, d.len());
    }
}
