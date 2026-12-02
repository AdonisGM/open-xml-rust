use std::fmt;

/// Errors produced while reading, manipulating or writing a package.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// I/O failure.
    Io(std::io::Error),
    /// The ZIP container is invalid.
    Zip(String),
    /// An XML part of the package infrastructure is invalid.
    Xml(openxml_xml::Error),
    /// A part name violates ECMA-376 Part 2 §6.2.2.
    InvalidPartName {
        /// The rejected name.
        name: String,
        /// Why it was rejected.
        reason: &'static str,
    },
    /// The package has no `[Content_Types].xml` stream.
    MissingContentTypes,
    /// A part has no content type.
    MissingContentType(String),
    /// A part with this name already exists.
    DuplicatePart(String),
    /// A required part is absent.
    MissingPart(String),
    /// A relationship is invalid.
    InvalidRelationship(String),
    /// The file is an encrypted package: open it with its password
    /// (`Package::from_encrypted_bytes`, feature `crypto`).
    Encrypted,
    /// The file is an OLE compound file (such as a binary Office document),
    /// not an Open XML package.
    CompoundFile,
    /// The password of an encrypted package is wrong.
    WrongPassword,
    /// An encrypted package cannot be decrypted or encrypted.
    Encryption(String),
    /// A package cannot be signed.
    Signature(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "I/O error: {e}"),
            Error::Zip(e) => write!(f, "invalid ZIP container: {e}"),
            Error::Xml(e) => write!(f, "invalid package XML: {e}"),
            Error::InvalidPartName { name, reason } => {
                write!(f, "invalid part name {name:?}: {reason}")
            }
            Error::MissingContentTypes => write!(f, "the package has no [Content_Types].xml"),
            Error::MissingContentType(p) => write!(f, "part {p} has no content type"),
            Error::DuplicatePart(p) => write!(f, "part {p} already exists"),
            Error::MissingPart(p) => write!(f, "part {p} does not exist"),
            Error::InvalidRelationship(m) => write!(f, "invalid relationship: {m}"),
            Error::Encrypted => write!(f, "the package is encrypted: open it with its password"),
            Error::CompoundFile => write!(
                f,
                "an OLE compound file (such as a binary Office document), not an Open XML package"
            ),
            Error::WrongPassword => write!(f, "the password is wrong"),
            Error::Encryption(m) => write!(f, "encrypted package: {m}"),
            Error::Signature(m) => write!(f, "digital signature: {m}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            Error::Xml(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<zip::result::ZipError> for Error {
    fn from(e: zip::result::ZipError) -> Self {
        match e {
            zip::result::ZipError::Io(io) => Error::Io(io),
            other => Error::Zip(other.to_string()),
        }
    }
}

impl From<openxml_xml::Error> for Error {
    fn from(e: openxml_xml::Error) -> Self {
        Error::Xml(e)
    }
}

/// Result alias for package operations.
pub type Result<T, E = Error> = std::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error as _;

    #[test]
    fn every_error_says_what_went_wrong() {
        let xml = openxml_xml::RawElement::parse("<a").unwrap_err();
        let cases: Vec<(Error, &str)> = vec![
            (Error::Io(std::io::Error::other("disk")), "I/O error: disk"),
            (Error::Zip("bad".into()), "invalid ZIP container: bad"),
            (Error::Xml(xml), "invalid package XML"),
            (
                Error::InvalidPartName {
                    name: "x".into(),
                    reason: "why",
                },
                "invalid part name \"x\": why",
            ),
            (Error::MissingContentTypes, "[Content_Types].xml"),
            (
                Error::MissingContentType("/a".into()),
                "part /a has no content type",
            ),
            (Error::DuplicatePart("/a".into()), "part /a already exists"),
            (Error::MissingPart("/a".into()), "part /a does not exist"),
            (Error::InvalidRelationship("r".into()), "invalid relationship: r"),
            (Error::Encrypted, "encrypted"),
            (Error::CompoundFile, "compound file"),
            (Error::WrongPassword, "password is wrong"),
            (Error::Encryption("e".into()), "encrypted package: e"),
            (Error::Signature("s".into()), "digital signature: s"),
        ];
        for (error, expected) in cases {
            assert!(error.to_string().contains(expected), "{error}");
            let has_source = matches!(error, Error::Io(_) | Error::Xml(_));
            assert_eq!(error.source().is_some(), has_source, "{error}");
        }
    }

    #[test]
    fn zip_errors_keep_io_errors() {
        let io: Error = zip::result::ZipError::Io(std::io::Error::other("x")).into();
        assert!(matches!(io, Error::Io(_)));
        let zip: Error = zip::result::ZipError::FileNotFound.into();
        assert!(matches!(zip, Error::Zip(_)));
        let xml: Error = openxml_xml::RawElement::parse("<a").unwrap_err().into();
        assert!(matches!(xml, Error::Xml(_)));
    }
}
