# Gwejh Code for VS Code

Basic editor support: syntax highlighting for `.gw`, snippets, and
commands to check, format (`gw fmt`), and run the current file with the
`gw` compiler. Set `gwejh.gwPath` if `gw` is not on your PATH.

Diagnostics, hover, completion, rename, references, and formatting are
provided by `gw lsp` (stdio); a bundled language client is not included
yet, so point your LSP client at `gw lsp` for those.

Install from source: copy this folder to `~/.vscode/extensions/gwejh-code`
or package it with `vsce package`.

Apache-2.0, same as Gwejh Code.
