#![doc = include_str!("../README.md")]

use quick_xml::XmlVersion;
use quick_xml::events::Event as XmlEvent;
use quick_xml::reader::Reader;
use std::fmt::Write as _;
use std::io::{Cursor, Read, Write};
use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

/// Path of the manifest inside a TAK data package zip.
pub const MANIFEST_PATH: &str = "MANIFEST/manifest.xml";

/// Errors produced while reading or writing TAK data packages, preferences, or URIs.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DataPkgError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("zip error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("XML error: {0}")]
    Xml(String),
    #[error("invalid archive entry path: {0}")]
    InvalidPath(String),
    #[error("missing MANIFEST/manifest.xml in data package")]
    MissingManifest,
    #[error("invalid enrollment URI: {0}")]
    Uri(String),
}

/// One `<Content>` entry inside `MANIFEST/manifest.xml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentEntry {
    pub zip_entry: String,
    pub ignore: bool,
}

/// Parsed `MANIFEST/manifest.xml` describing a TAK data package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub uid: String,
    pub name: String,
    pub on_receive_delete: bool,
    pub contents: Vec<ContentEntry>,
}

impl Manifest {
    /// Serialize the manifest to TAK `MANIFEST/manifest.xml`.
    #[must_use]
    pub fn to_xml(&self) -> String {
        let mut out = String::from("<MissionPackageManifest version=\"2\">\n  <Configuration>\n");
        let _ = writeln!(
            out,
            "    <Parameter name=\"uid\" value=\"{}\"/>",
            escape_attr(&self.uid)
        );
        let _ = writeln!(
            out,
            "    <Parameter name=\"name\" value=\"{}\"/>",
            escape_attr(&self.name)
        );
        let _ = writeln!(
            out,
            "    <Parameter name=\"onReceiveDelete\" value=\"{}\"/>",
            self.on_receive_delete
        );
        out.push_str("  </Configuration>\n  <Contents>\n");
        for entry in &self.contents {
            let _ = writeln!(
                out,
                "    <Content ignore=\"{}\" zipEntry=\"{}\"/>",
                entry.ignore,
                escape_attr(&entry.zip_entry)
            );
        }
        out.push_str("  </Contents>\n</MissionPackageManifest>\n");
        out
    }

    /// Parse `MANIFEST/manifest.xml`.
    ///
    /// # Errors
    /// Returns [`DataPkgError::Xml`] if XML parsing fails or required parameters are missing.
    pub fn from_xml(xml: &str) -> Result<Self, DataPkgError> {
        let mut reader = Reader::from_str(xml);
        let mut buf = Vec::new();
        let mut uid = None;
        let mut name = None;
        let mut on_receive_delete = false;
        let mut contents = Vec::new();

        loop {
            match reader.read_event_into(&mut buf) {
                Ok(XmlEvent::Start(node) | XmlEvent::Empty(node)) => {
                    match node.local_name().as_ref() {
                        b"Parameter" => {
                            if let (Some(key), Some(val)) =
                                (attr(&node, "name"), attr(&node, "value"))
                            {
                                match key.as_str() {
                                    "uid" => uid = Some(val),
                                    "name" => name = Some(val),
                                    "onReceiveDelete" => {
                                        on_receive_delete = val.eq_ignore_ascii_case("true");
                                    }
                                    _ => {}
                                }
                            }
                        }
                        b"Content" => {
                            if let Some(zip_entry) = attr(&node, "zipEntry") {
                                let ignore = attr(&node, "ignore")
                                    .is_some_and(|v| v.eq_ignore_ascii_case("true"));
                                contents.push(ContentEntry { zip_entry, ignore });
                            }
                        }
                        _ => {}
                    }
                }
                Ok(XmlEvent::Eof) => break,
                Err(err) => return Err(DataPkgError::Xml(err.to_string())),
                _ => {}
            }
            buf.clear();
        }

        Ok(Self {
            uid: uid.ok_or_else(|| DataPkgError::Xml("missing `uid` parameter".into()))?,
            name: name.ok_or_else(|| DataPkgError::Xml("missing `name` parameter".into()))?,
            on_receive_delete,
            contents,
        })
    }
}

/// In-memory representation of a TAK data package zip archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataPackage {
    pub manifest: Manifest,
    pub files: Vec<(String, Vec<u8>)>,
}

impl DataPackage {
    /// Encode the data package (manifest + payload files) as zip bytes.
    ///
    /// # Errors
    /// Returns [`DataPkgError::InvalidPath`] on unsafe entry names or [`DataPkgError::Zip`] on write errors.
    pub fn write_zip(&self) -> Result<Vec<u8>, DataPkgError> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            writer.start_file(MANIFEST_PATH, opts)?;
            writer.write_all(self.manifest.to_xml().as_bytes())?;

            for (path, bytes) in &self.files {
                validate_entry_path(path)?;
                writer.start_file(path, opts)?;
                writer.write_all(bytes)?;
            }
            writer.finish()?;
        }
        Ok(cursor.into_inner())
    }

    /// Decode a TAK data package from zip bytes.
    ///
    /// # Errors
    /// Returns [`DataPkgError::MissingManifest`], [`DataPkgError::InvalidPath`], or [`DataPkgError::Zip`].
    pub fn read_zip(bytes: &[u8]) -> Result<Self, DataPkgError> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
        let mut manifest_xml = None;
        let mut files = Vec::new();

        for idx in 0..archive.len() {
            let mut entry = archive.by_index(idx)?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name()?.into_owned();
            validate_entry_path(&name)?;
            let mut data = Vec::new();
            entry.read_to_end(&mut data)?;
            if name == MANIFEST_PATH {
                let text = String::from_utf8(data)
                    .map_err(|err| DataPkgError::Xml(format!("non-UTF-8 manifest: {err}")))?;
                manifest_xml = Some(text);
            } else {
                files.push((name, data));
            }
        }

        let manifest = Manifest::from_xml(&manifest_xml.ok_or(DataPkgError::MissingManifest)?)?;
        Ok(Self { manifest, files })
    }
}

/// ATAK/WinTAK `.pref` connection preference model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionPref {
    pub description: String,
    /// `host:port:protocol` (for example `tak.example:8089:ssl`).
    pub connect_string: String,
    pub ca_location: Option<String>,
    pub ca_password: Option<String>,
    pub client_cert_location: Option<String>,
    pub client_cert_password: Option<String>,
    pub enroll_for_cert: bool,
}

impl ConnectionPref {
    /// Render a TAK `.pref` XML document.
    #[must_use]
    pub fn to_xml(&self) -> String {
        let mut out = String::from(
            "<?xml version='1.0' encoding='ASCII' standalone='yes'?>\n<preferences>\n",
        );
        out.push_str("  <preference version=\"1\" name=\"cot_streams\">\n");
        out.push_str("    <entry key=\"count\" class=\"class java.lang.Integer\">1</entry>\n");
        let _ = writeln!(
            out,
            "    <entry key=\"description0\" class=\"class java.lang.String\">{}</entry>",
            escape_text(&self.description)
        );
        out.push_str(
            "    <entry key=\"enabled0\" class=\"class java.lang.Boolean\">true</entry>\n",
        );
        let _ = writeln!(
            out,
            "    <entry key=\"connectString0\" class=\"class java.lang.String\">{}</entry>",
            escape_text(&self.connect_string)
        );
        let _ = writeln!(
            out,
            "    <entry key=\"enrollForCertificateWithTrust0\" class=\"class java.lang.Boolean\">{}</entry>",
            self.enroll_for_cert
        );
        out.push_str(
            "  </preference>\n  <preference version=\"1\" name=\"com.atakmap.app_preferences\">\n",
        );
        if let Some(ca) = &self.ca_location {
            let _ = writeln!(
                out,
                "    <entry key=\"caLocation\" class=\"class java.lang.String\">{}</entry>",
                escape_text(ca)
            );
        }
        if let Some(pw) = &self.ca_password {
            let _ = writeln!(
                out,
                "    <entry key=\"caPassword\" class=\"class java.lang.String\">{}</entry>",
                escape_text(pw)
            );
        }
        if let Some(cert) = &self.client_cert_location {
            let _ = writeln!(
                out,
                "    <entry key=\"certificateLocation\" class=\"class java.lang.String\">{}</entry>",
                escape_text(cert)
            );
        }
        if let Some(pw) = &self.client_cert_password {
            let _ = writeln!(
                out,
                "    <entry key=\"clientPassword\" class=\"class java.lang.String\">{}</entry>",
                escape_text(pw)
            );
        }
        out.push_str("  </preference>\n</preferences>\n");
        out
    }

    /// Parse a TAK `.pref` XML document.
    ///
    /// # Errors
    /// Returns [`DataPkgError::Xml`] if XML is malformed or `connectString0` is missing.
    pub fn from_xml(xml: &str) -> Result<Self, DataPkgError> {
        let mut reader = Reader::from_str(xml);
        let mut buf = Vec::new();
        let mut current_key: Option<String> = None;

        let mut description = String::new();
        let mut connect_string = None;
        let mut ca_location = None;
        let mut ca_password = None;
        let mut client_cert_location = None;
        let mut client_cert_password = None;
        let mut enroll_for_cert = false;

        loop {
            match reader.read_event_into(&mut buf) {
                Ok(XmlEvent::Start(node)) if node.local_name().as_ref() == b"entry" => {
                    current_key = attr(&node, "key");
                }
                Ok(XmlEvent::Text(text)) => {
                    if let Some(key) = current_key.as_deref() {
                        let val = text
                            .decode()
                            .map_err(|err| DataPkgError::Xml(err.to_string()))?
                            .into_owned();
                        match key {
                            "description0" => description = val,
                            "connectString0" => connect_string = Some(val),
                            "caLocation" => ca_location = Some(val),
                            "caPassword" => ca_password = Some(val),
                            "certificateLocation" => client_cert_location = Some(val),
                            "clientPassword" => client_cert_password = Some(val),
                            "enrollForCertificateWithTrust0" => {
                                enroll_for_cert = val.eq_ignore_ascii_case("true");
                            }
                            _ => {}
                        }
                    }
                }
                Ok(XmlEvent::End(_)) => current_key = None,
                Ok(XmlEvent::Eof) => break,
                Err(err) => return Err(DataPkgError::Xml(err.to_string())),
                _ => {}
            }
            buf.clear();
        }

        Ok(Self {
            description,
            connect_string: connect_string
                .ok_or_else(|| DataPkgError::Xml("missing `connectString0` entry".into()))?,
            ca_location,
            ca_password,
            client_cert_location,
            client_cert_password,
            enroll_for_cert,
        })
    }
}

/// Parsed TAK enrollment URI (`tak://com.atakmap.app/enroll?host=...&port=8446&username=...&token=...`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnrollmentUri {
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub token: Option<String>,
}

impl EnrollmentUri {
    /// Format as a `tak://com.atakmap.app/enroll` URI.
    #[must_use]
    pub fn to_uri(&self) -> String {
        let mut uri = format!(
            "tak://com.atakmap.app/enroll?host={}&port={}",
            self.host, self.port
        );
        if let Some(user) = &self.username {
            let _ = write!(uri, "&username={user}");
        }
        if let Some(token) = &self.token {
            let _ = write!(uri, "&token={token}");
        }
        uri
    }

    /// Parse a `tak://com.atakmap.app/enroll?...` URI.
    ///
    /// # Errors
    /// Returns [`DataPkgError::Uri`] if the scheme, path, host, or port is invalid.
    pub fn parse(uri: &str) -> Result<Self, DataPkgError> {
        let rest = uri
            .strip_prefix("tak://com.atakmap.app/enroll?")
            .ok_or_else(|| {
                DataPkgError::Uri("expected `tak://com.atakmap.app/enroll?...`".into())
            })?;
        let mut host = None;
        let mut port = 8446_u16;
        let mut username = None;
        let mut token = None;
        for pair in rest.split('&') {
            if pair.is_empty() {
                continue;
            }
            let Some((key, value)) = pair.split_once('=') else {
                return Err(DataPkgError::Uri(format!("malformed query pair `{pair}`")));
            };
            match key {
                "host" => host = Some(value.to_owned()),
                "port" => {
                    port = value
                        .parse()
                        .map_err(|_| DataPkgError::Uri(format!("invalid port `{value}`")))?;
                }
                "username" => username = Some(value.to_owned()),
                "token" => token = Some(value.to_owned()),
                _ => {}
            }
        }
        let host = host
            .filter(|h| !h.is_empty())
            .ok_or_else(|| DataPkgError::Uri("missing `host` parameter".into()))?;
        Ok(Self {
            host,
            port,
            username,
            token,
        })
    }
}

fn validate_entry_path(path: &str) -> Result<(), DataPkgError> {
    if path.is_empty()
        || path.starts_with('/')
        || path.starts_with('\\')
        || path.split(['/', '\\']).any(|seg| seg == "..")
    {
        return Err(DataPkgError::InvalidPath(path.to_owned()));
    }
    Ok(())
}

fn attr(node: &quick_xml::events::BytesStart<'_>, name: &str) -> Option<String> {
    node.try_get_attribute(name)
        .ok()
        .flatten()
        .and_then(|a| a.normalized_value(XmlVersion::Implicit1_0).ok())
        .map(std::borrow::Cow::into_owned)
}

fn escape_attr(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
