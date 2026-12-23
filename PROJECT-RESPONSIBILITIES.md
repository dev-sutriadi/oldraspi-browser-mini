# Raspi + Alpine + Rust App

## Ecosystem-wide ownership contract

| Repository | Responsibility | Explicitly out of scope |
|---|---|---|
| oldraspi-desktop | Architecture, roadmap, shared desktop contracts, decisions, APPLICATIONS.md inventory | App source, OS image build, APK packaging/signing/publication |
| raspi-lite | Alpine 3.25 ARMv6 image, boot/kernel/firmware, base system, X11, IceWM, image CI/releases and hardware tests | App source/releases, APKBUILD and APK repository |
| apkrepo | APKBUILD, package dependencies/layout, APK build/signing, APKINDEX and public publication | App source and OS image |
| App repositories | Source, app tests, ARMv6 CI/build, GitHub Releases, binary/checksum/docs and packaging metadata | APKBUILD/signing/index/public APK deployment and OS image changes |

## Shared rules

- Target Raspberry Pi 1, ARMv6/armhf, Alpine Linux 3.25, X11 and IceWM. Optimize binary size, RAM/CPU, startup and dependency count.
- Keep executable names consistent. Special names: Calculator rcalc, Marberry rmberry, Tetris rtris.
- Port existing software before creating new applications. Do not add optional applications to the OS image without an explicit need.
- Every testable app version must have a GitHub Release. Tags are created/pushed by GitHub Actions only.
- Distinguish CI build, ARMv6 verification, QEMU execution, physical Pi test, GitHub Release, APK publication, and desktop integration. Never infer one from another.
- APKBUILDs exist only in apkrepo unless explicitly requested otherwise. OS images are released only from raspi-lite.
- Verify the public signed APKINDEX and package URL after Pages deployment before announcing an APK as available.
- Update oldraspi-desktop/APPLICATIONS.md when release, executable, package, distribution, test or integration status changes.

## This repository's role: application implementation and release

Own Browser Mini source, architecture, UI/UX, documentation, tests, and issue fixes. Canonical executable is rbrowse.

- Optimize for Pi 1 ARMv6 / Alpine 3.25 / X11: small binary, low RAM/CPU, fast startup, minimal dependencies.
- Keep JavaScript execution limitations and direct/proxy mode requirements explicit; do not imply full modern-browser compatibility.
- Maintain native tests and ARMv6 musl CI; verify ELF ABI and CPU target.
- Publish every testable version through GitHub Actions as a GitHub Release with ARMv6 binary, SHA256 checksum, installation/use/test notes, and desktop entry.
- Create/push tags through GitHub Actions only.
- APKBUILD, signing, APKINDEX and public distribution belong only to apkrepo. OS/image changes belong to raspi-lite.
- Report CI, QEMU and physical Pi 1 results separately. Update oldraspi-desktop/APPLICATIONS.md when release, dependency, package readiness, or test status changes.

## Related repositories

- https://github.com/dev-sutriadi/oldraspi-desktop
- https://github.com/sutriadi/raspi-lite
- https://github.com/dev-sutriadi/apkrepo
