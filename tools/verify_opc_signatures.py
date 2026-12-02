"""Checks the digital signatures of Office packages (ECMA-376 Part 2 §13)
independently of the Rust implementation.

Written from the specifications (XML Signature, Canonical XML 1.0, the
relationship transform of ECMA-376 Part 2 §13.2.4.24, PKCS #1 v1.5) with
lxml for parsing and canonicalization and `cryptography` for X.509 and RSA,
so that signatures made by `openxml_opc::signature::sign` can be checked by
code that shares nothing with it.

    python3 -m pip install lxml cryptography
    python3 tools/verify_opc_signatures.py FILE.docx [FILE.xlsx ...]

Prints one line per signature, `OK` or `BAD` with what failed, and exits
with status 1 when any signature fails. It checks that the content is
intact; it does not judge the certificate (chain, dates, revocation).
"""

import argparse
import base64
import hashlib
import posixpath
import sys
import zipfile
from typing import Callable, Dict, List, Optional, Tuple

from lxml import etree
from cryptography import x509

DS = "http://www.w3.org/2000/09/xmldsig#"
NS = {"ds": DS, "xd": "http://uri.etsi.org/01903/v1.3.2#"}
RELS = "http://schemas.openxmlformats.org/package/2006/relationships"
ORIGIN = "http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/origin"
SIGNATURE = "http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/signature"
REL_TRANSFORM = "http://schemas.openxmlformats.org/package/2006/RelationshipTransform"

DIGESTS: Dict[str, Callable] = {
    DS + "sha1": hashlib.sha1,
    "http://www.w3.org/2001/04/xmlenc#sha256": hashlib.sha256,
    "http://www.w3.org/2001/04/xmldsig-more#sha384": hashlib.sha384,
    "http://www.w3.org/2001/04/xmlenc#sha512": hashlib.sha512,
}

# Signature method: hash and the DER of its AlgorithmIdentifier's OID.
SIGNATURE_METHODS: Dict[str, Tuple[Callable, bytes]] = {
    DS + "rsa-sha1": (hashlib.sha1, bytes.fromhex("06052b0e03021a")),
    "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256": (
        hashlib.sha256,
        bytes.fromhex("0609608648016503040201"),
    ),
    "http://www.w3.org/2001/04/xmldsig-more#rsa-sha384": (
        hashlib.sha384,
        bytes.fromhex("0609608648016503040202"),
    ),
    "http://www.w3.org/2001/04/xmldsig-more#rsa-sha512": (
        hashlib.sha512,
        bytes.fromhex("0609608648016503040203"),
    ),
}


def c14n(element) -> bytes:
    """Canonical XML 1.0 of an element and its descendants.

    lxml's own subtree canonicalization adds wrong `xmlns=""` declarations,
    and a deep copy drops unused ancestor namespaces, which inclusive
    canonicalization keeps: the copy is rebuilt under a root that declares
    every namespace in scope.
    """
    root = etree.Element(element.tag, attrib=dict(element.attrib), nsmap=element.nsmap)
    root.text = element.text
    for child in element:
        root.append(etree.fromstring(etree.tostring(child)))
    # Attributes in the xml namespace are inherited by the apex.
    for ancestor in element.iterancestors():
        for name, value in ancestor.attrib.items():
            if name.startswith("{http://www.w3.org/XML/1998/namespace}") and name not in root.attrib:
                root.set(name, value)
    return etree.tostring(root, method="c14n")


def b64(text: Optional[str]) -> bytes:
    return base64.b64decode("".join((text or "").split()))


def der_length(n: int) -> bytes:
    if n < 0x80:
        return bytes([n])
    body = n.to_bytes((n.bit_length() + 7) // 8, "big")
    return bytes([0x80 | len(body)]) + body


def der_sequence(*items: bytes) -> bytes:
    body = b"".join(items)
    return b"\x30" + der_length(len(body)) + body


def rsa_pkcs1_verify(public_key, signature: bytes, message: bytes, method: str) -> bool:
    """PKCS #1 v1.5 verification accepting the DigestInfo with or without
    NULL parameters (RFC 8017 §9.2, note 2)."""
    hash_fn, oid = SIGNATURE_METHODS[method]
    numbers = public_key.public_numbers()
    size = (numbers.n.bit_length() + 7) // 8
    if len(signature) != size:
        return False
    em = pow(int.from_bytes(signature, "big"), numbers.e, numbers.n).to_bytes(size, "big")
    digest = b"\x04" + der_length(len(hash_fn().digest())) + hash_fn(message).digest()
    for algorithm in (der_sequence(oid, b"\x05\x00"), der_sequence(oid)):
        info = der_sequence(algorithm, digest)
        padding = size - len(info) - 3
        if padding >= 8 and em == b"\x00\x01" + b"\xff" * padding + b"\x00" + info:
            return True
    return False


def relationship_transform(data: bytes, ids: set, types: set) -> bytes:
    """ECMA-376 Part 2 §13.2.4.24: the selected relationships, by id, with
    their target mode, canonicalized."""
    root = etree.fromstring(data)
    selected = [
        r
        for r in root
        if r.tag == "{%s}Relationship" % RELS and (r.get("Id") in ids or r.get("Type") in types)
    ]
    out = etree.Element("{%s}Relationships" % RELS, nsmap={None: RELS})
    for r in sorted(selected, key=lambda r: r.get("Id")):
        copy = etree.SubElement(out, "{%s}Relationship" % RELS)
        for name, value in r.attrib.items():
            copy.set(name, value)
        if copy.get("TargetMode") is None:
            copy.set("TargetMode", "Internal")
    return etree.tostring(out, method="c14n")


def rels_name(part: str) -> str:
    directory, name = posixpath.split(part)
    return posixpath.join(directory, "_rels", name + ".rels")


def targets(z: zipfile.ZipFile, source: str, rel_type: str) -> List[str]:
    """Internal targets of a part's relationships of one type (`""` for the
    package), as ZIP item names."""
    name = rels_name(source) if source else "_rels/.rels"
    if name not in z.namelist():
        return []
    base = posixpath.dirname(source) if source else ""
    out = []
    for r in etree.fromstring(z.read(name)):
        if r.get("Type") == rel_type and r.get("TargetMode") != "External":
            target = r.get("Target")
            path = target[1:] if target.startswith("/") else posixpath.join(base, target)
            out.append(posixpath.normpath(path))
    return out


def signature_parts(z: zipfile.ZipFile) -> List[str]:
    parts = []
    for origin in targets(z, "", ORIGIN):
        parts.extend(targets(z, origin, SIGNATURE))
    return parts


def check(z: zipfile.ZipFile, name: str) -> Tuple[int, List[str]]:
    """The number of signed parts and the problems of one signature."""
    problems: List[str] = []
    root = etree.fromstring(z.read(name))
    ids = {e.get("Id"): e for e in root.iter() if e.get("Id")}

    def digest_ok(reference, octets: bytes) -> bool:
        algorithm = reference.find("ds:DigestMethod", NS).get("Algorithm")
        if algorithm not in DIGESTS:
            problems.append("unknown digest " + algorithm)
            return True
        expected = b64(reference.find("ds:DigestValue", NS).text)
        return DIGESTS[algorithm](octets).digest() == expected

    signed_info = root.find("ds:SignedInfo", NS)
    parts = 0
    for reference in signed_info.findall("ds:Reference", NS):
        uri = reference.get("URI")
        target = ids.get(uri[1:]) if uri.startswith("#") else None
        if target is None:
            problems.append("reference " + uri)
            continue
        if not digest_ok(reference, c14n(target)):
            problems.append("object " + uri)
        manifest = target.find("ds:Manifest", NS)
        if manifest is None:
            continue
        for part_ref in manifest.findall("ds:Reference", NS):
            part_uri = part_ref.get("URI")
            path = part_uri.split("?")[0].lstrip("/")
            if path not in z.namelist():
                problems.append("missing " + part_uri)
                continue
            data = z.read(path)
            transform = part_ref.find(".//ds:Transform[@Algorithm='%s']" % REL_TRANSFORM, NS)
            if transform is not None:
                selected_ids = {e.get("SourceId") for e in transform if e.get("SourceId")}
                selected_types = {e.get("SourceType") for e in transform if e.get("SourceType")}
                data = relationship_transform(data, selected_ids, selected_types)
            parts += 1
            if not digest_ok(part_ref, data):
                problems.append("part " + part_uri)

    cert_der = b64(root.find(".//ds:X509Certificate", NS).text)
    cert = x509.load_der_x509_certificate(cert_der)
    method = signed_info.find("ds:SignatureMethod", NS).get("Algorithm")
    value = b64(root.find("ds:SignatureValue", NS).text)
    if method not in SIGNATURE_METHODS:
        problems.append("unknown signature method " + method)
    elif not rsa_pkcs1_verify(cert.public_key(), value, c14n(signed_info), method):
        problems.append("signature value")

    # XAdES: the signed properties name the certificate.
    cert_digest = root.find(".//xd:SigningCertificate//xd:CertDigest", NS)
    if cert_digest is not None:
        if not digest_ok(cert_digest, cert_der):
            problems.append("certificate digest")
        serial = root.find(".//xd:SigningCertificate//ds:X509SerialNumber", NS)
        if serial is not None and int(serial.text) != cert.serial_number:
            problems.append("certificate serial")
    if parts == 0:
        problems.append("no signed parts")
    return parts, problems


def main(argv: List[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("files", nargs="+")
    args = parser.parse_args(argv)
    failed = False
    for path in args.files:
        with zipfile.ZipFile(path) as z:
            names = signature_parts(z)
            if not names:
                print("--- %s: no signatures" % path)
            for name in names:
                parts, problems = check(z, name)
                failed = failed or bool(problems)
                status = "BAD" if problems else "OK "
                print("%s %s %s: %d parts %s" % (status, path, name, parts, ", ".join(problems)))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
