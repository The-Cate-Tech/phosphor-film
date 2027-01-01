# Security

## Reporting

Please report security problems privately: open the
[Security tab](https://github.com/The-Cate-Tech/phosphor-film/security) and choose **Report a
vulnerability**. If that button isn't there, open an issue that only asks for a private
contact, and leave the details out of it. Say what happens, on which version, and how to
make it happen.

## How this is checked

**Every week**, an automatic scan looks for leaked secrets (gitleaks, the whole git
history) and dependencies with known vulnerabilities (OSV-Scanner).
The results are public under [Actions](https://github.com/The-Cate-Tech/phosphor-film/actions/workflows/security-scan.yml).

**Every release** comes with `SHA256SUMS`, so you can check that your download arrived intact.

**Last review: 22 December 2026.**

- Source: the whole git history was searched for secrets and for the published markers of
  LeaderboardCoup, the fake AI agent skills campaign reported that week. None found.
- Release files: the AppImage, and the RPM and .deb where there is one, were
  compared with the published checksums, then unpacked and searched for the same markers.
  All matched, and none had markers.
- Dependencies: no known vulnerabilities. One library, chrono, is no longer maintained and is
  due to be replaced.

This was not an antivirus scan, and it did not cover older releases or Flatpak contents. No scan
catches everything, so reports are welcome.

## Supported versions

Only the newest release gets fixes.

## History rewritten for privacy, 2027-01-01

A security and privacy audit found one person's first name in old commits of this repository. It was
removed from the history, so later commits and tags have new ids. Today's files and the app
didn't change. If you cloned this repository before, clone it again. Why, and what was checked:
[SECURITY-AUDITS.md](https://github.com/The-Cate-Tech/phosphor-suite/blob/main/SECURITY-AUDITS.md).
