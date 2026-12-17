//! SHA-256 against the published test vectors and the padding boundaries.

use drydock_core::sha256::sha256_hex;

#[test]
fn the_hash_of_a_message_is_its_sha256_in_lowercase_hex() {
    let a = |n: usize| "a".repeat(n);
    let rows = [
        (
            "the empty message",
            String::new(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        ),
        (
            "abc",
            "abc".to_owned(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        (
            "a message of two blocks",
            "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq".to_owned(),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
        ),
        (
            "55 bytes, the longest that pads into one block",
            a(55),
            "9f4390f8d30c2dd92ec9f095b65e2b9ae9b0a925a5258e241c9f1e910f734318",
        ),
        (
            "56 bytes, whose length spills into a second block",
            a(56),
            "b35439a4ac6f0948b6d6f9e3c6af0f5f590ce20f1bde7090ef7970686ec6738a",
        ),
        (
            "64 bytes, exactly one block",
            a(64),
            "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb",
        ),
        (
            "a million a",
            a(1_000_000),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0",
        ),
    ];
    for (case, message, expected) in rows {
        assert_eq!(sha256_hex(message.as_bytes()), expected, "{case}");
    }
}
