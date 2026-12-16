use openwave_backend::range::{parse_range, RangeParse};

#[test]
fn parse_range_cubre_formatos_habituales() {
    assert_eq!(parse_range(None, 100), RangeParse::None);
    assert_eq!(parse_range(Some(""), 100), RangeParse::None);
    assert_eq!(parse_range(Some("items=0-1"), 100), RangeParse::None);
    assert_eq!(parse_range(Some("bytes=0-1, 3-4"), 100), RangeParse::None);
    assert_eq!(
        parse_range(Some("bytes=0-"), 100),
        RangeParse::Range { start: 0, end: 99 }
    );
    assert_eq!(
        parse_range(Some("bytes=10-19"), 100),
        RangeParse::Range { start: 10, end: 19 }
    );
    assert_eq!(
        parse_range(Some("bytes=10-500"), 100),
        RangeParse::Range { start: 10, end: 99 }
    );
    assert_eq!(
        parse_range(Some("bytes=-10"), 100),
        RangeParse::Range { start: 90, end: 99 }
    );
    assert_eq!(parse_range(Some("bytes=100-"), 100), RangeParse::Invalid);
    assert_eq!(parse_range(Some("bytes=20-10"), 100), RangeParse::Invalid);
    assert_eq!(parse_range(Some("bytes=-0"), 100), RangeParse::Invalid);
    assert_eq!(parse_range(Some("bytes=abc-"), 100), RangeParse::Invalid);
    assert_eq!(parse_range(Some("bytes=0-"), 0), RangeParse::Invalid);
}
