# Security

## Report a problem

Use [private vulnerability reporting](https://github.com/ReynkeDeVos/indentforge/security/advisories/new) on GitHub. Please do not open a public issue. Fixes go into the newest release only.

## What Indentforge does on your machine

- It reads the files you name, their `.editorconfig` and ignore files, and writes formatted files only with `format` or `--write`.
- It keeps a [cache](REFERENCE.md#cache) that holds only hashes of files.
- It makes no network connections, sends no telemetry and starts no other programs. The editor extensions start only the formatter they contain.
- It never builds your project or runs code from it.
