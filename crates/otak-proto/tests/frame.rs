// Synthetic fixtures; see testdata/cot/README.md.
use otak_cot::Event;
use otak_proto::{
    FrameError, MAX_FRAME_LEN, Payload, ProtocolVersion, StreamDecoder, mesh_decode, mesh_encode,
    stream_encode,
};

fn load(name: &str) -> Event {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/cot/");
    Event::from_xml(&std::fs::read_to_string(format!("{path}{name}")).unwrap()).unwrap()
}

fn sa() -> Event {
    load("atak_sa.xml")
}

fn chat() -> Event {
    load("geochat.xml")
}

/// Protobuf reorders typed attributes; compare canonical form.
fn canonical(mut event: Event) -> Event {
    for element in &mut event.detail.elements {
        element.attrs.sort_by(|left, right| left.0.cmp(&right.0));
    }
    event.semantic()
}

fn drain(decoder: &mut StreamDecoder) -> Vec<Payload> {
    let mut out = Vec::new();
    while let Some(payload) = decoder.next() {
        out.push(payload.unwrap());
    }
    out
}

#[test]
fn mesh_v1_roundtrip() {
    let bytes = mesh_encode(&sa(), ProtocolVersion::V1).unwrap();
    assert_eq!(&bytes[..3], &[0xBF, 0x01, 0xBF]);
    assert_eq!(
        canonical(mesh_decode(&bytes).unwrap().into_event()),
        canonical(sa())
    );
}

#[test]
fn mesh_v0_roundtrip_and_bare_xml() {
    let bytes = mesh_encode(&sa(), ProtocolVersion::V0).unwrap();
    assert_eq!(&bytes[..3], &[0xBF, 0x00, 0xBF]);
    assert!(matches!(mesh_decode(&bytes).unwrap(), Payload::Xml(_)));
    let mut bare = b"\xEF\xBB\xBF \n".to_vec();
    bare.extend_from_slice(sa().to_xml().as_bytes());
    assert_eq!(mesh_decode(&bare).unwrap().into_event(), sa());
    assert!(matches!(
        mesh_decode(b"\xBF\x02\xBFx"),
        Err(FrameError::BadMagic(2))
    ));
}

#[test]
fn v1_split_bytewise() {
    let mut decoder = StreamDecoder::new(ProtocolVersion::V1);
    let bytes = [
        stream_encode(&sa(), ProtocolVersion::V1).unwrap(),
        stream_encode(&chat(), ProtocolVersion::V1).unwrap(),
    ]
    .concat();
    let mut out = Vec::new();
    for byte in bytes {
        decoder.push(&[byte]);
        out.extend(drain(&mut decoder));
    }
    assert_eq!(out.len(), 2);
    assert!(matches!(out[0], Payload::Proto(_)));
}

#[test]
fn v1_rejects_huge_prefix_without_payload() {
    let mut decoder = StreamDecoder::new(ProtocolVersion::V1);
    decoder.push(&[0xBF, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F]);
    assert!(matches!(decoder.next(), Some(Err(FrameError::TooLarge(_)))));
}

#[test]
fn v1_exact_limit_waits_and_one_over_rejects() {
    let mut decoder = StreamDecoder::new(ProtocolVersion::V1);
    let mut prefix = vec![0xBF];
    prost::encoding::encode_varint(MAX_FRAME_LEN as u64, &mut prefix);
    decoder.push(&prefix);
    assert!(decoder.next().is_none());

    let mut decoder = StreamDecoder::new(ProtocolVersion::V1);
    let mut prefix = vec![0xBF];
    prost::encoding::encode_varint(MAX_FRAME_LEN as u64 + 1, &mut prefix);
    decoder.push(&prefix);
    assert!(matches!(decoder.next(), Some(Err(FrameError::TooLarge(_)))));
}

#[test]
fn v1_bad_magic_and_overlong_varint() {
    let mut decoder = StreamDecoder::new(ProtocolVersion::V1);
    decoder.push(&[0x00, 0x01]);
    assert!(matches!(
        decoder.next(),
        Some(Err(FrameError::BadMagic(0x00)))
    ));

    let mut decoder = StreamDecoder::new(ProtocolVersion::V1);
    decoder.push(&[
        0xBF, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80,
    ]);
    assert!(matches!(decoder.next(), Some(Err(FrameError::BadVarint))));
}

#[test]
fn v1_coalesced_and_partitioned_frames() {
    let bytes = [
        stream_encode(&sa(), ProtocolVersion::V1).unwrap(),
        stream_encode(&chat(), ProtocolVersion::V1).unwrap(),
    ]
    .concat();
    for size in [3, 5, 7, 13] {
        let mut decoder = StreamDecoder::new(ProtocolVersion::V1);
        let mut out = Vec::new();
        for chunk in bytes.chunks(size) {
            decoder.push(chunk);
            out.extend(drain(&mut decoder));
        }
        assert_eq!(out.len(), 2, "chunk size {size}");
    }
    let mut decoder = StreamDecoder::new(ProtocolVersion::V1);
    decoder.push(&bytes);
    assert_eq!(drain(&mut decoder).len(), 2);
}

#[test]
fn v0_multiple_with_declaration_and_whitespace() {
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{}\n\n{}",
        sa().to_xml(),
        chat().to_xml()
    );
    let mut decoder = StreamDecoder::new(ProtocolVersion::V0);
    decoder.push(xml.as_bytes());
    let out = drain(&mut decoder);
    assert_eq!(out.len(), 2);
    assert_eq!(out[1].event(), &chat());
}

#[test]
fn v0_cdata_close_tag_is_not_a_boundary() {
    let xml = load("plugin_detail.xml").to_xml();
    let mut decoder = StreamDecoder::new(ProtocolVersion::V0);
    decoder.push(xml.as_bytes());
    let out = drain(&mut decoder);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].event(), &load("plugin_detail.xml"));
}

#[test]
fn v0_comment_is_not_a_boundary() {
    let xml = sa()
        .to_xml()
        .replace("<detail>", "<detail><!-- </event> -->");
    let mut decoder = StreamDecoder::new(ProtocolVersion::V0);
    decoder.push(xml.as_bytes());
    assert_eq!(drain(&mut decoder).len(), 1);
}

#[test]
fn v0_unterminated_too_large_discards_buffer() {
    let mut decoder = StreamDecoder::new(ProtocolVersion::V0);
    decoder.push(b"<event ");
    let filler = vec![b' '; MAX_FRAME_LEN];
    decoder.push(&filler);
    assert!(matches!(decoder.next(), Some(Err(FrameError::TooLarge(_)))));
    decoder.push(sa().to_xml().as_bytes());
    assert_eq!(drain(&mut decoder).len(), 1);
}

#[test]
fn switch_version_mid_buffer() {
    let v0 = stream_encode(&sa(), ProtocolVersion::V0).unwrap();
    let v1 = stream_encode(&chat(), ProtocolVersion::V1).unwrap();
    let mut decoder = StreamDecoder::new(ProtocolVersion::V0);
    decoder.push(&[v0, v1].concat());
    let first = decoder.next().unwrap().unwrap();
    assert!(matches!(first, Payload::Xml(_)));
    decoder.set_version(ProtocolVersion::V1);
    let second = decoder.next().unwrap().unwrap();
    assert!(matches!(second, Payload::Proto(_)));
    assert_eq!(canonical(second.into_event()), canonical(chat()));
}
