# Security and distribution

This preview uses user-selected local audio, a loopback-only HTTP/WebSocket server and a user-started child process. It does not require administrator rights or disabling security software. Only use trusted local HTML/configuration; custom HTML is executable browser content. The official Riot HTTPS adapter currently permits the local self-signed certificate when no custom CA is configured, so this is not strong process authentication. Local processes with access to loopback can call compatibility endpoints; do not expose them through a proxy or public bind. Network redirects from local service clients are disabled.

## Build evidence

The Windows CI resolves Cargo.lock if missing, records the exact lock, then builds and tests with --locked. The generated lock must still be reviewed and committed to ensure repeatability across runs. The on-demand dependency security audit uses version-pinned tools and fails on RustSec vulnerabilities or unapproved dependency sources. This separate workflow is not a per-commit preview build gate. Review its results before public release. CI generates a CycloneDX Cargo dependency inventory (includes build dependencies; not a binary-level analysis). Actions are pinned to commit IDs. The packaging script copies an explicit allowlist and checks each ZIP entry against its source. Defender scans the executable and final ZIP; unavailable/failed scans, changed hashes or new detections stop the release. Security evidence is uploaded separately even when the build fails. Artifact attestations establish provenance, not absence of malware or Authenticode trust.

Verify the inner ZIP SHA-256 against SHA256SUMS.txt. With the official GitHub CLI, verify the exact file using:
    gh attestation verify LOL-Sound-Engine-Windows-x64-PREVIEW.zip --repo kassadinqvo-arch/LOL-Sound-Engine
The outer Actions download wrapper is created by GitHub, not the package script, and is not the attested inner ZIP.

No Authenticode certificate is configured; do not install a self-signed certificate to suppress warnings. A clean scan cannot establish that Firefox/Google Safe Browsing will accept the file. Do not bypass a warning or add exclusions. Record the exact artifact/run, hash and browser warning; if the independently reviewed file is clean, ask the relevant vendor for false-positive review. Never upload personal settings or private audio as evidence.

Report security concerns privately to the maintainer. Do not include access tokens, machine paths or private configuration in public issues.

### Hosted Windows archive scanning
Run 47490353584 passed RustSec, source checks, build, 35 Rust tests, browser/HTTP/Python tests, the executable scan, and archive integrity checks. Publication stopped before the ZIP scan because the runner reported DisableArchiveScanning enabled. The workflow now enables archive scanning using the documented Defender preference on disposable GitHub-hosted runners only and verifies the effective setting before building and before/after the ZIP scan. If policy prevents this, the build fails closed. No exclusions or security weakening are used. This does not modify end-user machines. The new run must succeed before a preview can be published.

### Development preview versus formal audit
Routine preview builds prioritize usable Windows artifacts: locked compilation, unit/integration tests, Defender scans (including the ZIP), explicit package allowlist, hashes and provenance remain. The costly cargo-audit/cargo-deny installation and dependency audit are now a separate manually invoked workflow, to run when dependencies change or before formal distribution. No audit result is implied by a preview build. New commits cancel superseded preview runs to avoid wasting runner time. No antivirus settings are weakened.

### Separate SBOM format validation
Preview run 47494232856 passed 36 Rust tests, Windows compilation, browser/HTTP/Python tests, both Defender scans, ZIP validation and EXE/ZIP provenance, but the additional SBOM attestation rejected the generated CycloneDX document. Routine previews retain the generated dependency inventory and EXE/ZIP provenance; separate SBOM format validation and attestation are now optional in the manually dispatched audit workflow using a successful preview run ID. The exact downloaded ZIP and EXE provenance are verified before attestation. Until that separate step succeeds, the inventory is not a validated or attested SBOM. This does not bypass any malware scan or file-integrity check.
