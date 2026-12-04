use forge_web::percent_decode;

#[test]
fn percent_decode_cjk_order_word() {
    assert_eq!(percent_decode("%E8%AE%A2%E5%8D%95"), "订单");
}

#[test]
fn percent_decode_plus_as_space() {
    assert_eq!(percent_decode("a+b"), "a b");
}

#[test]
fn percent_decode_ascii_passthrough() {
    assert_eq!(percent_decode("hello"), "hello");
}
