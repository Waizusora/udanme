# Security Policy

## Reporting a vulnerability

Please do not disclose exploitable vulnerabilities in public issues. Use GitHub's private vulnerability reporting feature for this repository when available.

## Security expectations

- Treat all media files and network packets as untrusted input.
- Validate lengths, offsets, dimensions, timestamps, and arithmetic before allocation or indexing.
- Avoid unbounded allocations and uncontrolled recursion.
- Add regression tests for security-relevant parser and decoder failures.
- Fuzz parsers and stateful protocol handling as those components are introduced.
