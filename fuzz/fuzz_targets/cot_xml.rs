#![no_main]
use libfuzzer_sys::fuzz_target;
use otak_cot::Event;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data)
        && let Ok(event) = Event::from_xml(text)
    {
        let xml = event.to_xml();
        assert_eq!(Event::from_xml(&xml).as_ref(), Ok(&event));
    }
});
