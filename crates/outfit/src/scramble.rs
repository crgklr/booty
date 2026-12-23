// Also part of build.rs, so it uses nothing else of the crate.

/// Scrambles, and done again with the same key, puts back. It hides a word from a search, not from somebody determined.
fn scramble(mut key: u64, word: &[u8]) -> Vec<u8> {
    let next = |byte: &u8| {
        // SplitMix64.
        key = key.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = key;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        byte ^ (mixed ^ (mixed >> 31)) as u8
    };
    word.iter().map(next).collect()
}
