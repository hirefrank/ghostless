//! Exact port of CPython's `random.Random` Mersenne Twister (MT19937).
//!
//! Matches CPython `_randommodule.c` (`init_genrand`, `init_by_array`,
//! `random_seed` for `int` seeds, `genrand_uint32`, `random_random`,
//! `getrandbits`) and `Lib/random.py` (`_randbelow_with_getrandbits`,
//! `sample` with both pool-based and set-based branches, and `shuffle`)
//! so seeded holdout splits match the Python oracle bit-for-bit.

use std::collections::HashSet;

const N: usize = 624;
const M: usize = 397;
const MATRIX_A: u32 = 0x9908_b0df;
const UPPER_MASK: u32 = 0x8000_0000;
const LOWER_MASK: u32 = 0x7fff_ffff;

/// CPython-compatible MT19937 pseudorandom number generator.
#[derive(Debug, Clone)]
pub struct Mt19937 {
    mt: [u32; N],
    index: usize,
}

impl Mt19937 {
    /// Construct and seed from a signed 64-bit integer, matching `random.Random(seed)`.
    ///
    /// CPython converts `int` seeds via `abs(seed)` split into little-endian 32-bit
    /// words (with `0` encoded as `[0]`) and passes them to `init_by_array`.
    pub fn from_seed(seed: i64) -> Self {
        let mut key = Vec::with_capacity(2);
        let mut v = seed.unsigned_abs();
        loop {
            key.push((v & 0xffff_ffff) as u32);
            v >>= 32;
            if v == 0 {
                break;
            }
        }
        Self::from_key(&key)
    }

    /// Construct and seed from an arbitrary slice of 32-bit unsigned words
    /// (`init_by_array`).
    pub fn from_key(init_key: &[u32]) -> Self {
        let mut rng = Self::init_genrand(19650218);
        if init_key.is_empty() {
            return rng;
        }
        let mut i: usize = 1;
        let mut j: usize = 0;
        let key_len = init_key.len();
        let mut k = N.max(key_len);

        while k > 0 {
            let prev = rng.mt[i - 1];
            rng.mt[i] = (rng.mt[i] ^ ((prev ^ (prev >> 30)).wrapping_mul(1_664_525)))
                .wrapping_add(init_key[j])
                .wrapping_add(j as u32);
            i += 1;
            j += 1;
            if i >= N {
                rng.mt[0] = rng.mt[N - 1];
                i = 1;
            }
            if j >= key_len {
                j = 0;
            }
            k -= 1;
        }

        let mut k = N - 1;
        while k > 0 {
            let prev = rng.mt[i - 1];
            rng.mt[i] = (rng.mt[i] ^ ((prev ^ (prev >> 30)).wrapping_mul(1_566_083_941)))
                .wrapping_sub(i as u32);
            i += 1;
            if i >= N {
                rng.mt[0] = rng.mt[N - 1];
                i = 1;
            }
            k -= 1;
        }

        rng.mt[0] = UPPER_MASK;
        rng
    }

    fn init_genrand(s: u32) -> Self {
        let mut mt = [0u32; N];
        mt[0] = s;
        for mti in 1..N {
            let prev = mt[mti - 1];
            mt[mti] = 1_812_433_253u32
                .wrapping_mul(prev ^ (prev >> 30))
                .wrapping_add(mti as u32);
        }
        Self { mt, index: N }
    }

    /// Generate the next tempered 32-bit unsigned integer (`genrand_uint32`).
    pub fn next_u32(&mut self) -> u32 {
        if self.index >= N {
            self.twist();
        }
        let mut y = self.mt[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    fn twist(&mut self) {
        for kk in 0..(N - M) {
            let y = (self.mt[kk] & UPPER_MASK) | (self.mt[kk + 1] & LOWER_MASK);
            self.mt[kk] = self.mt[kk + M] ^ (y >> 1) ^ if (y & 1) != 0 { MATRIX_A } else { 0 };
        }
        for kk in (N - M)..(N - 1) {
            let y = (self.mt[kk] & UPPER_MASK) | (self.mt[kk + 1] & LOWER_MASK);
            self.mt[kk] = self.mt[kk + M - N] ^ (y >> 1) ^ if (y & 1) != 0 { MATRIX_A } else { 0 };
        }
        let y = (self.mt[N - 1] & UPPER_MASK) | (self.mt[0] & LOWER_MASK);
        self.mt[N - 1] = self.mt[M - 1] ^ (y >> 1) ^ if (y & 1) != 0 { MATRIX_A } else { 0 };
        self.index = 0;
    }

    /// Return a 53-bit precision float in `[0.0, 1.0)`, matching `random.Random.random()`.
    pub fn random(&mut self) -> f64 {
        let a = (self.next_u32() >> 5) as f64;
        let b = (self.next_u32() >> 6) as f64;
        (a * 67_108_864.0 + b) * (1.0 / 9_007_199_254_740_992.0)
    }

    /// Return a non-negative integer with `k` random bits (`0 <= k <= 64`),
    /// matching `random.Random.getrandbits(k)`.
    pub fn getrandbits(&mut self, k: u32) -> u64 {
        assert!(k <= 64, "getrandbits supports at most 64 bits, got {k}");
        if k == 0 {
            return 0;
        }
        if k <= 32 {
            return u64::from(self.next_u32() >> (32 - k));
        }
        // k in 33..=64: CPython fills little-endian 32-bit words, shifting only the final word.
        let low = u64::from(self.next_u32());
        let rem = k - 32;
        let high = u64::from(self.next_u32() >> (32 - rem));
        low | (high << 32)
    }

    /// Return a random integer in `[0, n)`, matching `random.Random._randbelow(n)`.
    pub fn randbelow(&mut self, n: usize) -> usize {
        assert!(n > 0, "randbelow requires n > 0");
        let k = usize::BITS - n.leading_zeros();
        let mut r = self.getrandbits(k) as usize;
        while r >= n {
            r = self.getrandbits(k) as usize;
        }
        r
    }

    /// Choose `k` unique random indices from `0..n`, matching `random.Random.sample(range(n), k)`.
    ///
    /// Implements both CPython's pool-based (`n <= setsize`) and set-based (`n > setsize`)
    /// branches verbatim.
    pub fn sample_indices(&mut self, n: usize, k: usize) -> Vec<usize> {
        assert!(k <= n, "Sample larger than population: k={k} > n={n}");
        let mut result = Vec::with_capacity(k);
        let mut setsize: usize = 21;
        if k > 5 {
            // Exact equivalent of `4 ** math.ceil(math.log(k * 3, 4))`.
            let target = k.saturating_mul(3);
            let mut pow4: usize = 1;
            while pow4 < target {
                pow4 = pow4.saturating_mul(4);
            }
            setsize = setsize.saturating_add(pow4);
        }
        if n <= setsize {
            let mut pool: Vec<usize> = (0..n).collect();
            for i in 0..k {
                let j = self.randbelow(n - i);
                result.push(pool[j]);
                pool[j] = pool[n - i - 1];
            }
        } else {
            let mut selected: HashSet<usize> = HashSet::with_capacity(k);
            for _ in 0..k {
                let mut j = self.randbelow(n);
                while !selected.insert(j) {
                    j = self.randbelow(n);
                }
                result.push(j);
            }
        }
        result
    }

    /// Choose `k` unique random elements from `population`, matching `random.Random.sample(population, k)`.
    pub fn sample<T: Clone>(&mut self, population: &[T], k: usize) -> Vec<T> {
        self.sample_indices(population.len(), k)
            .into_iter()
            .map(|idx| population[idx].clone())
            .collect()
    }

    /// Shuffle `slice` in place, matching `random.Random.shuffle(x)`.
    pub fn shuffle<T>(&mut self, slice: &mut [T]) {
        for i in (1..slice.len()).rev() {
            let j = self.randbelow(i + 1);
            slice.swap(i, j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_cpython_u32_and_random_sequences() {
        // Expected values generated from CPython 3.12 `random.Random(seed)`.
        let cases: &[(i64, [u32; 4], [f64; 3])] = &[
            (
                0,
                [3626764237, 1654615998, 3255389356, 3823568514],
                [0.8444218515250481, 0.7579544029403025, 0.420571580830845],
            ),
            (
                1,
                [577090037, 2444712010, 3639700191, 3445702192],
                [0.13436424411240122, 0.8474337369372327, 0.763774618976614],
            ),
            (
                -1,
                [577090037, 2444712010, 3639700191, 3445702192],
                [0.13436424411240122, 0.8474337369372327, 0.763774618976614],
            ),
            (
                7,
                [1390851128, 4071050724, 647892279, 1695753998],
                [0.32383276483316237, 0.15084917392450192, 0.6509344730398537],
            ),
            (
                27,
                [2785274337, 2061077104, 3012359258, 1190644202],
                [0.6484972199788831, 0.7013695409686748, 0.9570470026580679],
            ),
            (
                42,
                [2746317213, 478163327, 107420369, 3184935163],
                [
                    0.6394267984578837,
                    0.025010755222666936,
                    0.27502931836911926,
                ],
            ),
            (
                -42,
                [2746317213, 478163327, 107420369, 3184935163],
                [
                    0.6394267984578837,
                    0.025010755222666936,
                    0.27502931836911926,
                ],
            ),
            (
                1i64 << 32,
                [485306839, 1508871100, 1794561286, 4014597330],
                [0.11299430095636409, 0.41782886486292836, 0.0166763664992291],
            ),
            (
                (1i64 << 32) + 1,
                [991850117, 2151679444, 2200792185, 3616180723],
                [0.2309331037176915, 0.5124118614342635, 0.4145826832477072],
            ),
            (
                i64::MAX,
                [1359979423, 2819855560, 2711238091, 569878368],
                [0.3166448820870279, 0.631259308253863, 0.8035542479972343],
            ),
            (
                i64::MIN,
                [2377109768, 1691753470, 4039908392, 899083848],
                [0.5534639983914199, 0.9406144709090462, 0.24199432111690833],
            ),
        ];

        for &(seed, expected_u32s, expected_floats) in cases {
            let mut rng = Mt19937::from_seed(seed);
            let actual_u32s = [
                rng.next_u32(),
                rng.next_u32(),
                rng.next_u32(),
                rng.next_u32(),
            ];
            assert_eq!(actual_u32s, expected_u32s, "u32 mismatch for seed={seed}");

            let mut rng2 = Mt19937::from_seed(seed);
            let actual_floats = [rng2.random(), rng2.random(), rng2.random()];
            assert_eq!(
                actual_floats, expected_floats,
                "random() mismatch for seed={seed}"
            );
        }
    }

    #[test]
    fn matches_cpython_getrandbits() {
        let bit_widths = [0u32, 1, 5, 16, 31, 32, 33, 48, 63, 64];
        let cases: &[(i64, [u64; 10])] = &[
            (
                0,
                [
                    0,
                    1,
                    12,
                    49673,
                    1911784257,
                    1806341205,
                    173879092,
                    143911320859898,
                    3734858190654128613,
                    14458531974522955699,
                ],
            ),
            (
                42,
                [
                    0,
                    1,
                    3,
                    1639,
                    1592467581,
                    1181241943,
                    1051802512,
                    207297195852265,
                    6241451104962158503,
                    16457808150190122675,
                ],
            ),
            (
                i64::MIN,
                [
                    0,
                    1,
                    12,
                    61644,
                    449541924,
                    1039357674,
                    8457709179,
                    23856405055331,
                    6954673942165078718,
                    9281348672238038600,
                ],
            ),
        ];

        for &(seed, expected) in cases {
            let mut rng = Mt19937::from_seed(seed);
            let actual: Vec<u64> = bit_widths.iter().map(|&k| rng.getrandbits(k)).collect();
            assert_eq!(actual, expected, "getrandbits mismatch for seed={seed}");
        }
    }

    #[test]
    fn matches_cpython_across_twist_boundary() {
        let mut rng = Mt19937::from_seed(0);
        let seq: Vec<u32> = (0..630).map(|_| rng.next_u32()).collect();
        assert_eq!(
            [seq[0], seq[1], seq[623], seq[624], seq[625], seq[629]],
            [
                3626764237, 1654615998, 2390040247, 2229104038, 1244770883, 3385674489
            ]
        );
    }

    #[test]
    fn matches_cpython_sample_pool_and_set_branches() {
        let cases: &[(usize, usize, i64, &[usize])] = &[
            (2, 1, 0, &[1]),
            (2, 1, 1, &[0]),
            (2, 1, 27, &[1]),
            (4, 3, 0, &[3, 1, 0]),
            (10, 3, 7, &[5, 2, 6]),
            // Boundary n == setsize (21) vs n > setsize (22) with collision at seed=2
            (21, 5, 2, &[1, 2, 19, 11, 5]),
            (22, 5, 2, &[1, 2, 11, 5, 21]),
            (21, 5, 42, &[20, 3, 0, 8, 7]),
            (22, 5, 42, &[20, 3, 0, 8, 7]),
            // k=6 -> setsize=85: pool (n=30, n=85) vs set (n=86)
            (30, 6, 99, &[12, 29, 6, 19, 5, 7]),
            (85, 6, 99, &[51, 48, 25, 76, 22, 29]),
            (86, 6, 99, &[51, 48, 25, 76, 22, 29]),
            // Larger set-based samples
            (100, 10, 12345, &[53, 93, 1, 38, 47, 24, 34, 72, 55, 20]),
            (
                200,
                20,
                -7,
                &[
                    82, 38, 101, 166, 12, 18, 137, 24, 93, 149, 14, 129, 54, 9, 22, 111, 107, 17,
                    61, 23,
                ],
            ),
        ];

        for &(n, k, seed, expected) in cases {
            let mut rng = Mt19937::from_seed(seed);
            let actual = rng.sample_indices(n, k);
            assert_eq!(
                actual, expected,
                "sample(range({n}), {k}) mismatch for seed={seed}"
            );
        }
    }

    #[test]
    fn matches_cpython_shuffle() {
        let cases: &[(usize, i64, &[usize])] = &[
            (10, 0, &[7, 8, 1, 5, 3, 4, 2, 0, 9, 6]),
            (10, 42, &[7, 3, 2, 8, 5, 6, 9, 4, 0, 1]),
            (
                25,
                1337,
                &[
                    13, 8, 2, 0, 23, 9, 7, 16, 1, 24, 3, 15, 6, 4, 14, 21, 12, 10, 5, 20, 18, 11,
                    22, 17, 19,
                ],
            ),
        ];

        for &(n, seed, expected) in cases {
            let mut rng = Mt19937::from_seed(seed);
            let mut items: Vec<usize> = (0..n).collect();
            rng.shuffle(&mut items);
            assert_eq!(items, expected, "shuffle({n}) mismatch for seed={seed}");
        }
    }
}
