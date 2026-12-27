# Security policy

## Reporting a vulnerability

Please **do not** report security vulnerabilities in public GitHub issues.

Instead, report them privately using GitHub's **"Report a vulnerability"** form on the
Security tab:

<https://github.com/scottzach1/ztt/security/advisories/new>

When reporting, please include:

- A clear description of the issue and its potential impact
- Steps to reproduce or a minimal proof of concept
- The version or commit you tested, plus your compositor and build flags (GPU or CPU)
- Any suggested fix or mitigation, if you have one

## Supported versions

Only the latest release and the current `main` branch are supported.

## Response expectations

ztt is maintained by one person on a best-effort basis. Every report will be taken
seriously, but there is no guaranteed response or fix timeline.

## Security architecture

For the full threat model, systemd service hardening, the review so far, and known limits, see
[docs/security.md](docs/security.md).
