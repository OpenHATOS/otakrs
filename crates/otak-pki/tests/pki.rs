use otak_pki::{
    ClientKeyPair, KeyAlgorithm, PkiError, order_chain, read_identity_pkcs12,
    read_truststore_pkcs12, write_identity_pkcs12, write_truststore_pkcs12,
};
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, Issuer, KeyPair,
};

fn make_ca_and_leaf() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let ca_key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
    let mut ca_params = CertificateParams::default();
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let mut ca_dn = DistinguishedName::new();
    ca_dn.push(DnType::CommonName, "OTAK-TEST-CA");
    ca_params.distinguished_name = ca_dn;
    let ca_cert = ca_params.self_signed(&ca_key).unwrap();
    let issuer = Issuer::from_params(&ca_params, &ca_key);

    let leaf_key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
    let mut leaf_params = CertificateParams::default();
    let mut leaf_dn = DistinguishedName::new();
    leaf_dn.push(DnType::CommonName, "otak-client");
    leaf_params.distinguished_name = leaf_dn;
    let leaf_cert = leaf_params.signed_by(&leaf_key, &issuer).unwrap();

    (
        leaf_key.serialize_der(),
        leaf_cert.der().to_vec(),
        ca_cert.der().to_vec(),
    )
}

#[test]
fn generates_p256_and_rsa2048_csrs() {
    for algo in [KeyAlgorithm::P256, KeyAlgorithm::Rsa2048] {
        let pair = ClientKeyPair::generate(algo).unwrap();
        assert!(pair.private_key_pem().contains("BEGIN PRIVATE KEY"));
        assert_ne!(pair.private_key_der(), []);

        let reloaded = ClientKeyPair::from_pkcs8_pem(&pair.private_key_pem()).unwrap();
        assert_eq!(reloaded.private_key_der(), pair.private_key_der());

        let csr = pair.create_csr("alpha-1", Some("OTAK")).unwrap();
        assert!(csr.pem().contains("BEGIN CERTIFICATE REQUEST"));
        assert_ne!(csr.der(), []);
    }
}

#[test]
fn orders_reversed_chain_leaf_to_root() {
    let (_, leaf_der, ca_der) = make_ca_and_leaf();
    let ordered = order_chain(vec![ca_der.clone(), leaf_der.clone()]).unwrap();
    assert_eq!(ordered, vec![leaf_der, ca_der]);
}

#[test]
fn pkcs12_identity_and_truststore_roundtrip() {
    let (leaf_key_der, leaf_der, ca_der) = make_ca_and_leaf();

    // Pass reversed chain to verify write_identity_pkcs12 orders it leaf-first.
    let p12 = write_identity_pkcs12(
        "otak-client",
        &leaf_key_der,
        vec![ca_der.clone(), leaf_der.clone()],
        "atakatak",
    )
    .unwrap();

    let wrong = read_identity_pkcs12(&p12, "wrong");
    assert!(matches!(wrong, Err(PkiError::Passphrase)));

    let identity = read_identity_pkcs12(&p12, "atakatak").unwrap();
    assert_eq!(identity.key_der, leaf_key_der);
    assert_eq!(identity.chain_der, vec![leaf_der, ca_der.clone()]);

    let truststore = write_truststore_pkcs12(std::slice::from_ref(&ca_der), "atakatak").unwrap();
    assert!(matches!(
        read_truststore_pkcs12(&truststore, "wrong"),
        Err(PkiError::Passphrase)
    ));
    let certs = read_truststore_pkcs12(&truststore, "atakatak").unwrap();
    assert_eq!(certs, vec![ca_der]);
}
