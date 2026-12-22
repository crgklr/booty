//! SHA-256, because the build box has no crate for it. The original's hashes are the test.

pub struct Sha256 {
    state: [u32; 8],
    held: Vec<u8>,
    total: u64,
}

fn primes() -> impl Iterator<Item = u32> {
    (2u32..).filter(|n| (2..*n).take_while(|d| d * d <= *n).all(|d| n % d != 0))
}

/// The first 32 bits after the point of the square or cube root of `n`.
fn root(n: u32, cube: bool) -> u32 {
    let mut low = 0u128;
    let mut high = 1u128 << 40;
    let target = u128::from(n) << if cube { 96 } else { 64 };
    while high - low > 1 {
        let middle = (low + high) / 2;
        let power = if cube { middle * middle * middle } else { middle * middle };
        if power <= target { low = middle } else { high = middle }
    }
    low as u32
}

impl Sha256 {
    pub fn new() -> Self {
        let state: Vec<u32> = primes().take(8).map(|p| root(p, false)).collect();
        Sha256 { state: state.try_into().unwrap(), held: Vec::new(), total: 0 }
    }

    pub fn add(&mut self, data: &[u8]) {
        self.total += data.len() as u64;
        self.held.extend_from_slice(data);
        let whole = self.held.len() / 64 * 64;
        let k: Vec<u32> = primes().take(64).map(|p| root(p, true)).collect();
        for block in self.held[..whole].chunks(64) {
            let mut w: Vec<u32> = block.chunks(4).map(|b| u32::from_be_bytes(b.try_into().unwrap())).collect();
            for i in 16..64 {
                let (a, b) = (w[i - 15], w[i - 2]);
                let s0 = a.rotate_right(7) ^ a.rotate_right(18) ^ a >> 3;
                let s1 = b.rotate_right(17) ^ b.rotate_right(19) ^ b >> 10;
                w.push(w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1));
            }
            let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
            for i in 0..64 {
                let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                let t1 = h.wrapping_add(s1).wrapping_add(e & f ^ !e & g).wrapping_add(k[i]).wrapping_add(w[i]);
                let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                let t2 = s0.wrapping_add(a & b ^ a & c ^ b & c);
                (h, g, f, e, d, c, b, a) = (g, f, e, d.wrapping_add(t1), c, b, a, t1.wrapping_add(t2));
            }
            for (x, y) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
                *x = x.wrapping_add(y);
            }
        }
        self.held.drain(..whole);
    }

    pub fn finish(mut self) -> String {
        let bits = self.total * 8;
        let mut end = vec![0x80];
        while (self.held.len() + end.len()) % 64 != 56 {
            end.push(0);
        }
        end.extend(bits.to_be_bytes());
        self.add(&end);
        self.state.iter().map(|x| format!("{x:08x}")).collect()
    }
}
