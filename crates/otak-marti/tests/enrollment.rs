use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Router, extract::Query};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use otak_marti::{
    Auth, EnrollmentFormat, MartiClient, MartiError, NameEntry, parse_certificate_config_xml,
    parse_sign_client_json, parse_sign_client_xml,
};
use std::collections::HashMap;
use tokio::net::TcpListener;

#[test]
fn parses_certificate_config_and_enrollment_variants() {
    let xml = r#"
        <certificateConfig validityDays="365">
            <nameEntries>
                <nameEntry name="O" value="TAK"/>
                <nameEntry name="OU" value="OPS"/>
            </nameEntries>
        </certificateConfig>
    "#;
    let cfg = parse_certificate_config_xml(xml).unwrap();
    assert_eq!(cfg.validity_days, Some(365));
    assert_eq!(
        cfg.name_entries,
        vec![
            NameEntry {
                name: "O".into(),
                value: "TAK".into(),
            },
            NameEntry {
                name: "OU".into(),
                value: "OPS".into(),
            },
        ]
    );

    let leaf = STANDARD.encode(b"leaf-der");
    let ca0 = STANDARD.encode(b"ca0-der");
    let ca1 = STANDARD.encode(b"ca1-der");

    let json = format!(r#"{{"signedCert":"{leaf}","ca1":"{ca1}","ca0":"{ca0}"}}"#);
    let from_json = parse_sign_client_json(&json).unwrap();
    assert_eq!(from_json.signed_cert_der, b"leaf-der");
    assert_eq!(
        from_json.ca_chain_der,
        vec![b"ca0-der".to_vec(), b"ca1-der".to_vec()]
    );
    assert_eq!(
        from_json.full_chain_der(),
        vec![
            b"leaf-der".to_vec(),
            b"ca0-der".to_vec(),
            b"ca1-der".to_vec()
        ]
    );

    let resp_xml = format!(
        "<enrollment><signedCert>{leaf}</signedCert><ca>{ca0}</ca><ca>{ca1}</ca></enrollment>"
    );
    let from_xml = parse_sign_client_xml(&resp_xml).unwrap();
    assert_eq!(from_xml, from_json);
}

#[tokio::test]
async fn marti_enrollment_client_contract_roundtrip() {
    let expected_auth = format!("Basic {}", STANDARD.encode("alice:secret"));
    let auth_for_cfg = expected_auth.clone();
    let auth_for_sign = expected_auth;

    let app = Router::new()
        .route(
            "/Marti/api/tls/config",
            get(move |headers: HeaderMap| {
                let expected = auth_for_cfg.clone();
                async move {
                    if headers.get("authorization").and_then(|v| v.to_str().ok())
                        != Some(expected.as_str())
                    {
                        return (StatusCode::UNAUTHORIZED, "unauthorized".to_owned());
                    }
                    (
                        StatusCode::OK,
                        r#"<certificateConfig validityDays="180"><nameEntries><nameEntry name="O" value="OTAK"/></nameEntries></certificateConfig>"#.to_owned(),
                    )
                }
            }),
        )
        .route(
            "/Marti/api/tls/signClient/v2",
            post(
                move |headers: HeaderMap, Query(params): Query<HashMap<String, String>>, body: String| {
                    let expected = auth_for_sign.clone();
                    async move {
                        if headers.get("authorization").and_then(|v| v.to_str().ok())
                            != Some(expected.as_str())
                        {
                            return (StatusCode::UNAUTHORIZED, "unauthorized".to_owned());
                        }
                        assert_eq!(params.get("clientUid").map(String::as_str), Some("OTAK-1"));
                        assert!(body.contains("CSR-DATA"));
                        let leaf = STANDARD.encode(b"signed-leaf");
                        let ca0 = STANDARD.encode(b"signed-ca0");
                        let accept = headers
                            .get("accept")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("application/json");
                        if accept == "application/xml" {
                            (
                                StatusCode::OK,
                                format!("<enrollment><signedCert>{leaf}</signedCert><ca>{ca0}</ca></enrollment>"),
                            )
                        } else {
                            (
                                StatusCode::OK,
                                format!(r#"{{"signedCert":"{leaf}","ca0":"{ca0}"}}"#),
                            )
                        }
                    }
                },
            ),
        );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let base_url = format!("http://{addr}/Marti");
    let client = MartiClient::new(
        base_url.clone(),
        Auth::Basic {
            username: "alice".into(),
            password: "secret".into(),
        },
    );

    let cfg = client.tls_config().await.unwrap();
    assert_eq!(cfg.validity_days, Some(180));
    assert_eq!(cfg.name_entries.len(), 1);
    assert_eq!(cfg.name_entries[0].value, "OTAK");

    let json_cert = client
        .sign_client_v2("CSR-DATA", "OTAK-1", Some("0.1.0"), EnrollmentFormat::Json)
        .await
        .unwrap();
    assert_eq!(json_cert.signed_cert_der, b"signed-leaf");
    assert_eq!(json_cert.ca_chain_der, vec![b"signed-ca0".to_vec()]);

    let xml_cert = client
        .sign_client_v2("CSR-DATA", "OTAK-1", None, EnrollmentFormat::Xml)
        .await
        .unwrap();
    assert_eq!(xml_cert, json_cert);

    let bad_client = MartiClient::new(
        base_url,
        Auth::Basic {
            username: "alice".into(),
            password: "wrong".into(),
        },
    );
    let err = bad_client.tls_config().await.unwrap_err();
    assert!(matches!(err, MartiError::Status { status: 401, .. }));

    server.abort();
}
