import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";

export function generateTestCertificate(path, host) {
  const openssl = (...args) => execFileSync("openssl", args, { cwd: path, stdio: "pipe", timeout: 5_000 });
  openssl("req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-noenc", "-days", "1",
    "-subj", "/CN=OwlSpace ephemeral test CA", "-addext", "basicConstraints=critical,CA:TRUE",
    "-keyout", "ca.key", "-out", "ca.pem");
  openssl("req", "-new", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-noenc",
    "-subj", `/CN=${host}`, "-keyout", "leaf.key", "-out", "leaf.csr");
  writeFileSync(`${path}/leaf.ext`, `subjectAltName=DNS:${host}\nextendedKeyUsage=serverAuth\n`);
  openssl("x509", "-req", "-in", "leaf.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial",
    "-days", "1", "-extfile", "leaf.ext", "-out", "leaf.pem");
}
