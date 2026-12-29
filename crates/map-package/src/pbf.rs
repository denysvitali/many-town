//! Minimal RFC 1321 MD5, FNV-1a tie-breaker, and OpenStreetMap `.osm.pbf` writer.
//!
//! Keeps `map-package` self-contained without pulling heavy PBF or crypto crates.

use flate2::{write::ZlibEncoder, Compression};
use std::io::Write;

/// Deterministic 64-bit FNV-1a hash for order-independent tie-breaking.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Lowercase 32-char hexadecimal MD5 digest (RFC 1321), as expected by Geofabrik / `map-ingest`.
pub fn md5_hex(data: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14,
        20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6,
        10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501, 0x698098d8,
        0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340,
        0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87,
        0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c,
        0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039,
        0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92,
        0xffeff47d, 0x85845dd1, 0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];

    let mut a0: u32 = 0x6745_2301;
    let mut b0: u32 = 0xefcd_ab89;
    let mut c0: u32 = 0x98ba_dcfe;
    let mut d0: u32 = 0x1032_5476;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut m = [0u32; 16];
        for (i, word) in m.iter_mut().enumerate() {
            let o = i * 4;
            *word = u32::from_le_bytes([chunk[o], chunk[o + 1], chunk[o + 2], chunk[o + 3]]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | (!b & d), i),
                16..=31 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let temp = d;
            d = c;
            c = b;
            b = b.wrapping_add(a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(m[g]).rotate_left(S[i]));
            a = temp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut out = String::with_capacity(32);
    for word in [a0, b0, c0, d0] {
        for byte in word.to_le_bytes() {
            out.push_str(&format!("{byte:02x}"));
        }
    }
    out
}

#[derive(Clone, Debug)]
pub struct PbfNode {
    pub id: i64,
    pub lat: f64,
    pub lon: f64,
    pub tags: Vec<(String, String)>,
}

#[derive(Clone, Debug)]
pub struct PbfWay {
    pub id: i64,
    pub refs: Vec<i64>,
    pub tags: Vec<(String, String)>,
}

/// Encodes sorted nodes and ways into a valid OpenStreetMap `.osm.pbf` binary.
pub fn encode_osm_pbf(mut nodes: Vec<PbfNode>, mut ways: Vec<PbfWay>) -> Vec<u8> {
    nodes.sort_by_key(|n| n.id);
    nodes.dedup_by_key(|n| n.id);
    ways.sort_by_key(|w| w.id);
    ways.dedup_by_key(|w| w.id);

    let mut out = Vec::new();

    // 1. OSMHeader blob: required features OsmSchema-V0.6 and DenseNodes
    let mut header_block = Vec::new();
    pb_bytes(&mut header_block, 4, b"OsmSchema-V0.6");
    pb_bytes(&mut header_block, 4, b"DenseNodes");
    pb_bytes(&mut header_block, 16, b"many-town");
    write_blob(&mut out, b"OSMHeader", &header_block);

    // 2. OSMData PrimitiveBlock(s): keep blobs compact and sorted (nodes first, then ways)
    if !nodes.is_empty() {
        for chunk in nodes.chunks(8_000) {
            let block = encode_nodes_block(chunk);
            write_blob(&mut out, b"OSMData", &block);
        }
    }
    if !ways.is_empty() {
        for chunk in ways.chunks(4_000) {
            let block = encode_ways_block(chunk);
            write_blob(&mut out, b"OSMData", &block);
        }
    }
    out
}

struct StringTable {
    strings: Vec<String>,
    index: std::collections::BTreeMap<String, u32>,
}

impl StringTable {
    fn new() -> Self {
        let mut st = Self { strings: vec![String::new()], index: std::collections::BTreeMap::new() };
        st.index.insert(String::new(), 0);
        st
    }

    fn intern(&mut self, s: &str) -> u32 {
        if let Some(&idx) = self.index.get(s) {
            return idx;
        }
        let idx = self.strings.len() as u32;
        self.strings.push(s.to_owned());
        self.index.insert(s.to_owned(), idx);
        idx
    }

    fn encode(&self) -> Vec<u8> {
        let mut buf = Vec::new();
        for s in &self.strings {
            pb_bytes(&mut buf, 1, s.as_bytes());
        }
        buf
    }
}

fn encode_nodes_block(nodes: &[PbfNode]) -> Vec<u8> {
    let mut st = StringTable::new();
    // Use DenseNodes (field 2 of PrimitiveGroup) with granularity = 100 nanodegrees (1e-7 deg)
    let mut ids = Vec::new();
    let mut lats = Vec::new();
    let mut lons = Vec::new();
    let mut keys_vals = Vec::new();
    let (mut last_id, mut last_lat, mut last_lon) = (0i64, 0i64, 0i64);

    for n in nodes {
        let lat_dm = (n.lat * 1e7).round() as i64;
        let lon_dm = (n.lon * 1e7).round() as i64;
        pb_varint(&mut ids, zigzag(n.id - last_id));
        pb_varint(&mut lats, zigzag(lat_dm - last_lat));
        pb_varint(&mut lons, zigzag(lon_dm - last_lon));
        (last_id, last_lat, last_lon) = (n.id, lat_dm, lon_dm);
        for (k, v) in &n.tags {
            pb_varint(&mut keys_vals, u64::from(st.intern(k)));
            pb_varint(&mut keys_vals, u64::from(st.intern(v)));
        }
        pb_varint(&mut keys_vals, 0);
    }

    let mut dense = Vec::new();
    pb_bytes(&mut dense, 1, &ids);
    pb_bytes(&mut dense, 8, &lats);
    pb_bytes(&mut dense, 9, &lons);
    pb_bytes(&mut dense, 10, &keys_vals);

    let mut group = Vec::new();
    pb_bytes(&mut group, 2, &dense);

    let mut block = Vec::new();
    pb_bytes(&mut block, 1, &st.encode());
    pb_bytes(&mut block, 2, &group);
    pb_field_varint(&mut block, 17, 100); // granularity = 100
    block
}

fn encode_ways_block(ways: &[PbfWay]) -> Vec<u8> {
    let mut st = StringTable::new();
    let mut group = Vec::new();

    for w in ways {
        let mut keys = Vec::new();
        let mut vals = Vec::new();
        for (k, v) in &w.tags {
            pb_varint(&mut keys, u64::from(st.intern(k)));
            pb_varint(&mut vals, u64::from(st.intern(v)));
        }
        let mut refs = Vec::new();
        let mut last = 0i64;
        for &r in &w.refs {
            pb_varint(&mut refs, zigzag(r - last));
            last = r;
        }
        let mut way_msg = Vec::new();
        pb_field_varint(&mut way_msg, 1, w.id as u64);
        if !keys.is_empty() {
            pb_bytes(&mut way_msg, 2, &keys);
            pb_bytes(&mut way_msg, 3, &vals);
        }
        pb_bytes(&mut way_msg, 8, &refs);
        pb_bytes(&mut group, 3, &way_msg);
    }

    let mut block = Vec::new();
    pb_bytes(&mut block, 1, &st.encode());
    pb_bytes(&mut block, 2, &group);
    pb_field_varint(&mut block, 17, 100);
    block
}

fn write_blob(out: &mut Vec<u8>, kind: &[u8], raw_block: &[u8]) {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(raw_block).expect("zlib encode");
    let compressed = enc.finish().expect("zlib finish");

    let mut blob = Vec::new();
    pb_field_varint(&mut blob, 2, raw_block.len() as u64); // raw_size
    pb_bytes(&mut blob, 3, &compressed); // zlib_data

    let mut header = Vec::new();
    pb_bytes(&mut header, 1, kind); // type
    pb_field_varint(&mut header, 3, blob.len() as u64); // datasize

    // 4-byte big-endian BlobHeader length (starts with [0, 0, 0] for small headers)
    out.extend_from_slice(&(header.len() as u32).to_be_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(&blob);
}

fn zigzag(n: i64) -> u64 {
    ((n << 1) ^ (n >> 63)) as u64
}

fn pb_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8 & 0x7f) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn pb_field_varint(out: &mut Vec<u8>, tag: u32, v: u64) {
    pb_varint(out, u64::from(tag << 3));
    pb_varint(out, v);
}

fn pb_bytes(out: &mut Vec<u8>, tag: u32, bytes: &[u8]) {
    pb_varint(out, u64::from((tag << 3) | 2));
    pb_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_matches_rfc1321_vectors() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(md5_hex(b"The quick brown fox jumps over the lazy dog"), "9e107d9d372bb6826bd81d3542a419d6");
    }

    #[test]
    fn osm_pbf_starts_with_zero_prefix() {
        let pbf = encode_osm_pbf(
            vec![PbfNode { id: 1, lat: 47.37, lon: 8.54, tags: vec![("amenity".into(), "drinking_water".into())] }],
            vec![PbfWay { id: 10, refs: vec![1], tags: vec![("building".into(), "yes".into())] }],
        );
        assert_eq!(&pbf[..3], &[0, 0, 0]);
        assert!(pbf.len() > 32);
    }
}
