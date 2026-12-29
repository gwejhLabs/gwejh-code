// Basic Gwejh Code extension: syntax, snippets, and gw commands.
// Diagnostics/hover/completion come from `gw lsp`; wiring a full
// language client needs the vscode-languageclient dependency and is
// intentionally not bundled yet.
const vscode = require("vscode");
const { execFile } = require("child_process");

function gwPath() {
  return vscode.workspace.getConfiguration("gwejh").get("gwPath") || "gw";
}
function runGw(args, file) {
  const out = vscode.window.createOutputChannel("Gwejh Code");
  out.show(true);
  execFile(gwPath(), [...args, file], (err, stdout, stderr) => {
    out.append(stdout || "");
    out.append(stderr || "");
    if (err && !stdout && !stderr) out.appendLine(String(err));
  });
}
function activate(context) {
  const file = () => vscode.window.activeTextEditor?.document.uri.fsPath;
  context.subscriptions.push(
    vscode.commands.registerCommand("gwejh.check", () => file() && runGw(["check"], file())),
    vscode.commands.registerCommand("gwejh.run", () => file() && runGw(["run"], file())),
    vscode.commands.registerCommand("gwejh.format", async () => {
      const doc = vscode.window.activeTextEditor?.document;
      if (!doc) return;
      await doc.save();
      runGw(["fmt"], doc.uri.fsPath);
    })
  );
}
function deactivate() {}
module.exports = { activate, deactivate };
