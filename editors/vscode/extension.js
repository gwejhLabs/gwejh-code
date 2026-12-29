// Gwejh Code extension with a bundled minimal LSP client (no external
// dependencies): spawns `gw lsp`, speaks JSON-RPC over stdio, and maps
// diagnostics, hover, completion, definition, references, rename and
// document symbols into VS Code providers.
const vscode = require("vscode");
const { execFile, spawn } = require("child_process");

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

class LspClient {
  constructor(diagnostics) {
    this.diagnostics = diagnostics;
    this.seq = 0;
    this.pending = new Map();
    this.buffer = Buffer.alloc(0);
    this.proc = spawn(gwPath(), ["lsp"], { stdio: ["pipe", "pipe", "pipe"] });
    this.proc.stdout.on("data", (d) => this.onData(d));
    this.proc.on("error", () => {});
    this.request("initialize", {
      processId: process.pid,
      rootUri: vscode.workspace.workspaceFolders?.[0]?.uri.toString() || null,
      capabilities: {},
    }).then(() => {
      this.notify("initialized", {});
      for (const doc of vscode.workspace.textDocuments) this.open(doc);
    }).catch(() => {});
  }
  send(obj) {
    const body = JSON.stringify(obj);
    this.proc.stdin.write(`Content-Length: ${Buffer.byteLength(body)}\r\n\r\n${body}`);
  }
  request(method, params) {
    const id = ++this.seq;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.send({ jsonrpc: "2.0", id, method, params });
    });
  }
  notify(method, params) { this.send({ jsonrpc: "2.0", method, params }); }
  onData(data) {
    this.buffer = Buffer.concat([this.buffer, data]);
    for (;;) {
      const headEnd = this.buffer.indexOf("\r\n\r\n");
      if (headEnd < 0) return;
      const head = this.buffer.slice(0, headEnd).toString();
      const m = /Content-Length: (\d+)/i.exec(head);
      if (!m) { this.buffer = this.buffer.slice(headEnd + 4); continue; }
      const len = Number(m[1]);
      if (this.buffer.length < headEnd + 4 + len) return;
      const body = this.buffer.slice(headEnd + 4, headEnd + 4 + len).toString();
      this.buffer = this.buffer.slice(headEnd + 4 + len);
      let msg;
      try { msg = JSON.parse(body); } catch { continue; }
      if (msg.id !== undefined && this.pending.has(msg.id)) {
        const p = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) p.reject(new Error(msg.error.message || "LSP error"));
        else p.resolve(msg.result);
      } else if (msg.method === "textDocument/publishDiagnostics") {
        const uri = vscode.Uri.parse(msg.params.uri);
        const diags = (msg.params.diagnostics || []).map((d) => {
          const r = d.range;
          const range = new vscode.Range(r.start.line, r.start.character, r.end.line, r.end.character);
          const sev = [vscode.DiagnosticSeverity.Error, vscode.DiagnosticSeverity.Error,
            vscode.DiagnosticSeverity.Warning, vscode.DiagnosticSeverity.Information,
            vscode.DiagnosticSeverity.Hint][d.severity || 1];
          const diag = new vscode.Diagnostic(range, d.message, sev);
          diag.source = "gwejh";
          return diag;
        });
        this.diagnostics.set(uri, diags);
      }
    }
  }
  open(doc) {
    if (doc.languageId !== "gwejh") return;
    this.notify("textDocument/didOpen", { textDocument: {
      uri: doc.uri.toString(), languageId: "gwejh",
      version: doc.version, text: doc.getText() } });
  }
  change(doc) {
    if (doc.languageId !== "gwejh") return;
    this.notify("textDocument/didChange", {
      textDocument: { uri: doc.uri.toString(), version: doc.version },
      contentChanges: [{ text: doc.getText() }] });
  }
  close(doc) {
    if (doc.languageId !== "gwejh") return;
    this.notify("textDocument/didClose", { textDocument: { uri: doc.uri.toString() } });
    this.diagnostics.delete(doc.uri);
  }
  posParams(doc, pos) {
    return { textDocument: { uri: doc.uri.toString() },
             position: { line: pos.line, character: pos.character } };
  }
  dispose() {
    try { this.request("shutdown", null); this.notify("exit", null); } catch {}
    try { this.proc.kill(); } catch {}
  }
}

function toRange(r) {
  return new vscode.Range(r.start.line, r.start.character, r.end.line, r.end.character);
}
function toLocation(loc) {
  return new vscode.Location(vscode.Uri.parse(loc.uri), toRange(loc.range));
}

function activate(context) {
  const file = () => vscode.window.activeTextEditor?.document.uri.fsPath;
  const diagnostics = vscode.languages.createDiagnosticCollection("gwejh");
  const client = new LspClient(diagnostics);
  const sel = { language: "gwejh", scheme: "file" };
  context.subscriptions.push(
    diagnostics,
    { dispose: () => client.dispose() },
    vscode.commands.registerCommand("gwejh.check", () => file() && runGw(["check"], file())),
    vscode.commands.registerCommand("gwejh.run", () => file() && runGw(["run"], file())),
    vscode.commands.registerCommand("gwejh.format", async () => {
      const doc = vscode.window.activeTextEditor?.document;
      if (!doc) return;
      await doc.save();
      runGw(["fmt"], doc.uri.fsPath);
    }),
    vscode.workspace.onDidOpenTextDocument((d) => client.open(d)),
    vscode.workspace.onDidChangeTextDocument((e) => client.change(e.document)),
    vscode.workspace.onDidCloseTextDocument((d) => client.close(d)),
    vscode.languages.registerHoverProvider(sel, {
      async provideHover(doc, pos) {
        const r = await client.request("textDocument/hover", client.posParams(doc, pos)).catch(() => null);
        if (!r || !r.contents) return null;
        const value = typeof r.contents === "string" ? r.contents : r.contents.value;
        return new vscode.Hover(new vscode.MarkdownString(value || ""));
      },
    }),
    vscode.languages.registerCompletionItemProvider(sel, {
      async provideCompletionItems(doc, pos) {
        const r = await client.request("textDocument/completion", client.posParams(doc, pos)).catch(() => null);
        const items = Array.isArray(r) ? r : (r && r.items) || [];
        return items.map((it) => {
          const item = new vscode.CompletionItem(it.label, it.kind);
          item.detail = it.detail;
          item.documentation = it.documentation;
          return item;
        });
      },
    }, "."),
    vscode.languages.registerDefinitionProvider(sel, {
      async provideDefinition(doc, pos) {
        const r = await client.request("textDocument/definition", client.posParams(doc, pos)).catch(() => null);
        if (!r) return null;
        return (Array.isArray(r) ? r : [r]).map(toLocation);
      },
    }),
    vscode.languages.registerReferenceProvider(sel, {
      async provideReferences(doc, pos) {
        const r = await client.request("textDocument/references",
          { ...client.posParams(doc, pos), context: { includeDeclaration: true } }).catch(() => null);
        return (r || []).map(toLocation);
      },
    }),
    vscode.languages.registerRenameProvider(sel, {
      async provideRenameEdits(doc, pos, newName) {
        const r = await client.request("textDocument/rename",
          { ...client.posParams(doc, pos), newName }).catch(() => null);
        if (!r || !r.changes) return null;
        const edit = new vscode.WorkspaceEdit();
        for (const [uri, edits] of Object.entries(r.changes)) {
          for (const e of edits) edit.replace(vscode.Uri.parse(uri), toRange(e.range), e.newText);
        }
        return edit;
      },
    }),
    vscode.languages.registerDocumentSymbolProvider(sel, {
      async provideDocumentSymbols(doc) {
        const r = await client.request("textDocument/documentSymbol",
          { textDocument: { uri: doc.uri.toString() } }).catch(() => null);
        return (r || []).map((s) => new vscode.DocumentSymbol(
          s.name, s.detail || "", s.kind, toRange(s.range), toRange(s.selectionRange || s.range)));
      },
    })
  );
}
function deactivate() {}
module.exports = { activate, deactivate };
