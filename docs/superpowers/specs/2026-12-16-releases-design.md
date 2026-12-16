# Public builds and releases

Publish this project at `github.com/alanhoff/herderd` using the local
`gh` login. Keep the Cargo package and executable named `herdrd`.
Include the project source, not local credentials, state or proof logs.
The separate daemon work owns Windows support. Use its completed source
for the first release rather than shipping a partial set of binaries.

## Approaches

Use a single GitHub Actions workflow and `gh release create`. A release
generator adds configuration for installers we do not need, and a
tag-triggered workflow would require a separate tagging step. Publish
`v0.1.0` on the first successful build instead of waiting for the next bump.

## Release contract

- Build on pull requests and pushes to `main`. Only `main` can publish.
- Read the package version from `Cargo.toml`. Publish a new version once,
  tagged `v<version>` at the commit that built it. Ordinary pushes do not
  replace a release or require a manual tag.
- Build Linux glibc and static Linux musl for x64 and ARM64, Windows x64
  and macOS ARM64 on native runners. Package `herdrd` as tar.gz on Unix
  and `herdrd.exe` as zip on Windows. Keep herdr-core a separate install.
- Publish only after all six builds succeed, with `SHA256SUMS` and generated
  release notes. Only the publishing job gets repository write access,
  using GitHub's built-in token, not the local credential.
