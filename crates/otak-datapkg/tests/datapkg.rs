use otak_datapkg::{
    ConnectionPref, ContentEntry, DataPackage, DataPkgError, EnrollmentUri, Manifest,
};

#[test]
fn data_package_zip_and_manifest_roundtrip() {
    let pref = ConnectionPref {
        description: "OTAK Server".into(),
        connect_string: "tak.example:8089:ssl".into(),
        ca_location: Some("certs/truststore.p12".into()),
        ca_password: Some("atakatak".into()),
        client_cert_location: Some("certs/client.p12".into()),
        client_cert_password: Some("atakatak".into()),
        enroll_for_cert: true,
    };
    let pref_xml = pref.to_xml();
    let parsed_pref = ConnectionPref::from_xml(&pref_xml).unwrap();
    assert_eq!(parsed_pref, pref);

    let pkg = DataPackage {
        manifest: Manifest {
            uid: "pkg-001".into(),
            name: "OTAK Profile".into(),
            on_receive_delete: true,
            contents: vec![ContentEntry {
                zip_entry: "certs/server.pref".into(),
                ignore: false,
            }],
        },
        files: vec![("certs/server.pref".into(), pref_xml.into_bytes())],
    };

    let bytes = pkg.write_zip().unwrap();
    let decoded = DataPackage::read_zip(&bytes).unwrap();
    assert_eq!(decoded, pkg);
}

#[test]
fn rejects_path_traversal_entry() {
    let pkg = DataPackage {
        manifest: Manifest {
            uid: "bad".into(),
            name: "bad".into(),
            on_receive_delete: false,
            contents: vec![],
        },
        files: vec![("../evil.txt".into(), b"nope".to_vec())],
    };
    assert!(matches!(pkg.write_zip(), Err(DataPkgError::InvalidPath(_))));
}

#[test]
fn enrollment_uri_roundtrip() {
    let uri = EnrollmentUri {
        host: "tak.example".into(),
        port: 8446,
        username: Some("alice".into()),
        token: Some("tok123".into()),
    };
    let rendered = uri.to_uri();
    assert_eq!(
        rendered,
        "tak://com.atakmap.app/enroll?host=tak.example&port=8446&username=alice&token=tok123"
    );
    assert_eq!(EnrollmentUri::parse(&rendered).unwrap(), uri);
    assert!(matches!(
        EnrollmentUri::parse("https://tak.example"),
        Err(DataPkgError::Uri(_))
    ));
}
