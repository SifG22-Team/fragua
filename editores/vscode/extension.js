// Une VS Code (y Cursor) con `fragua lsp`. Sin dependencias: el protocolo es JSON por la
// entrada y la salida estándar, y aquí solo se usa lo que el servidor sabe hacer.
const vscode = require('vscode');
const { spawn } = require('child_process');

const LANG = 'fragua';
const spanish = vscode.env.language.startsWith('es');
const tr = (es, en) => (spanish ? es : en);

let server = null;
let falls = 0;
let log, problems, lensesChanged, hintsChanged;

function compiler() {
  return vscode.workspace.getConfiguration('fragua').get('ruta') || 'fragua';
}

class Server {
  constructor() {
    this.next = 0;
    this.waiting = new Map();
    this.data = Buffer.alloc(0);
    this.dead = false;
    this.p = spawn(compiler(), ['lsp'], { env: { ...process.env, FRAGUA_LANG: spanish ? 'es' : 'en' }, windowsHide: true });
    this.p.on('error', (e) => this.stop(e.code === 'ENOENT'));
    this.p.on('exit', () => {
      if (this.dead) return;
      this.stop(false);
      // Se ha caído: se levanta otra vez, pero no sin fin.
      if (++falls <= 3) server = new Server();
    });
    this.p.stdin.on('error', () => {});
    this.p.stderr.on('data', (d) => log.append(d.toString()));
    this.p.stdout.on('data', (d) => this.receive(d));
    this.ask('initialize', { processId: process.pid, capabilities: { workspace: { codeLens: { refreshSupport: true } } } });
    this.tell('initialized', {});
    for (const d of vscode.workspace.textDocuments) this.open(d);
  }
  send(m) {
    if (this.dead) return;
    const b = Buffer.from(JSON.stringify({ jsonrpc: '2.0', ...m }));
    this.p.stdin.write(`Content-Length: ${b.length}\r\n\r\n`);
    this.p.stdin.write(b);
  }
  tell(method, params) {
    this.send({ method, params });
  }
  ask(method, params) {
    if (this.dead) return Promise.resolve(null);
    const id = ++this.next;
    return new Promise((done) => {
      this.waiting.set(id, done);
      this.send({ id, method, params });
    });
  }
  receive(d) {
    this.data = Buffer.concat([this.data, d]);
    for (;;) {
      const end = this.data.indexOf('\r\n\r\n');
      if (end < 0) return;
      const size = Number(/content-length: *(\d+)/i.exec(this.data.toString('latin1', 0, end))[1]);
      if (this.data.length < end + 4 + size) return;
      const m = JSON.parse(this.data.toString('utf8', end + 4, end + 4 + size));
      this.data = this.data.subarray(end + 4 + size);
      this.handle(m);
    }
  }
  handle(m) {
    if (m.method === 'textDocument/publishDiagnostics') {
      const list = m.params.diagnostics.map((d) => {
        const x = new vscode.Diagnostic(range(d.range), d.message, d.severity - 1);
        x.source = d.source;
        return x;
      });
      problems.set(vscode.Uri.parse(m.params.uri), list);
      hintsChanged.fire();
    } else if (m.method === 'workspace/codeLens/refresh') {
      this.send({ id: m.id, result: null });
      lensesChanged.fire();
    } else if (this.waiting.has(m.id)) {
      this.waiting.get(m.id)(m.result ?? null);
      this.waiting.delete(m.id);
    }
  }
  open(d) {
    if (d.languageId === LANG && d.uri.scheme === 'file') {
      this.tell('textDocument/didOpen', { textDocument: { uri: d.uri.toString(), languageId: LANG, version: d.version, text: d.getText() } });
    }
  }
  stop(missing) {
    if (this.dead) return;
    this.dead = true;
    for (const done of this.waiting.values()) done(null);
    this.waiting.clear();
    if (missing) {
      const open = tr('Abrir ajustes', 'Open settings');
      vscode.window
        .showErrorMessage(tr(`No encuentro el compilador «${compiler()}». Indica dónde está en el ajuste «fragua.ruta».`, `Cannot find the compiler "${compiler()}". Set its path in the "fragua.ruta" setting.`), open)
        .then((x) => x && vscode.commands.executeCommand('workbench.action.openSettings', 'fragua.ruta'));
    }
  }
}

const range = (r) => new vscode.Range(r.start.line, r.start.character, r.end.line, r.end.character);
const place = (d, p) => ({ textDocument: { uri: d.uri.toString() }, position: p && { line: p.line, character: p.character } });

/// Ejecuta el compilador sobre el archivo abierto, en el terminal de VS Code.
async function task(command) {
  const d = vscode.window.activeTextEditor?.document;
  if (!d || d.languageId !== LANG) return;
  if (!vscode.workspace.isTrusted) {
    return vscode.window.showWarningMessage(tr('Para ejecutar código, primero confía en esta carpeta.', 'To run code, trust this folder first.'));
  }
  if (!(await d.save()) && d.isDirty) return;
  const cwd = vscode.workspace.getWorkspaceFolder(d.uri)?.uri.fsPath ?? vscode.Uri.joinPath(d.uri, '..').fsPath;
  const run = new vscode.ProcessExecution(compiler(), [command, d.uri.fsPath], { cwd });
  const t = new vscode.Task({ type: 'process' }, vscode.TaskScope.Workspace, `fragua ${command}`, 'fragua', run);
  t.presentationOptions = { clear: true, showReuseMessage: false };
  return vscode.tasks.executeTask(t);
}

function activate(context) {
  log = vscode.window.createOutputChannel('Fragua');
  problems = vscode.languages.createDiagnosticCollection(LANG);
  lensesChanged = new vscode.EventEmitter();
  hintsChanged = new vscode.EventEmitter();
  const only = { language: LANG, scheme: 'file' };
  const { languages: l, workspace: w, commands: c } = vscode;
  const restart = () => {
    if (server) {
      server.stop(false);
      server.p.kill();
    }
    falls = 0;
    problems.clear();
    server = new Server();
  };
  const symbols = { 6: 'Method', 10: 'Enum', 12: 'Function', 23: 'Struct', 24: 'Event' };
  context.subscriptions.push(
    log, problems, lensesChanged, hintsChanged,
    w.onDidOpenTextDocument((d) => server.open(d)),
    w.onDidChangeTextDocument(({ document: d, contentChanges }) => {
      if (d.languageId === LANG && d.uri.scheme === 'file' && contentChanges.length) {
        server.tell('textDocument/didChange', { textDocument: { uri: d.uri.toString(), version: d.version }, contentChanges: [{ text: d.getText() }] });
      }
    }),
    w.onDidCloseTextDocument((d) => d.languageId === LANG && server.tell('textDocument/didClose', place(d))),
    w.onDidChangeConfiguration((e) => e.affectsConfiguration('fragua.ruta') && restart()),
    l.registerHoverProvider(only, {
      async provideHover(d, p) {
        const r = await server.ask('textDocument/hover', place(d, p));
        return r && new vscode.Hover(new vscode.MarkdownString(r.contents.value));
      },
    }),
    l.registerDefinitionProvider(only, {
      async provideDefinition(d, p) {
        const r = await server.ask('textDocument/definition', place(d, p));
        return r && new vscode.Location(vscode.Uri.parse(r.uri), range(r.range));
      },
    }),
    l.registerCompletionItemProvider(only, {
      async provideCompletionItems(d, p) {
        const r = await server.ask('textDocument/completion', place(d, p));
        return (r ?? []).map((i) => {
          const x = new vscode.CompletionItem(i.label, i.kind - 1);
          x.detail = i.detail;
          x.documentation = i.documentation;
          x.sortText = i.sortText;
          return x;
        });
      },
    }, '.'),
    l.registerDocumentSymbolProvider(only, {
      async provideDocumentSymbols(d) {
        const r = await server.ask('textDocument/documentSymbol', place(d));
        return (r ?? []).map((s) => new vscode.DocumentSymbol(s.name, '', vscode.SymbolKind[symbols[s.kind]], range(s.range), range(s.selectionRange)));
      },
    }),
    l.registerInlayHintsProvider(only, {
      onDidChangeInlayHints: hintsChanged.event,
      async provideInlayHints(d, visible) {
        const r = await server.ask('textDocument/inlayHint', place(d));
        return (r ?? []).map((h) => new vscode.InlayHint(new vscode.Position(h.position.line, h.position.character), h.label, vscode.InlayHintKind.Type)).filter((h) => visible.contains(h.position));
      },
    }),
    l.registerCodeLensProvider(only, {
      onDidChangeCodeLenses: lensesChanged.event,
      async provideCodeLenses(d) {
        const r = await server.ask('textDocument/codeLens', place(d));
        return (r ?? []).map((x) => new vscode.CodeLens(range(x.range), x.command));
      },
    }),
    c.registerCommand('fragua.buscar', (uri) => {
      // Buscar un fallo ejecuta el código del archivo: solo en carpetas de confianza.
      if (vscode.workspace.isTrusted) return server.ask('workspace/executeCommand', { command: 'fragua.buscar', arguments: [uri] });
      return vscode.window.showWarningMessage(tr('Buscar un fallo ejecuta el código: primero confía en esta carpeta.', 'Looking for a failure runs the code: trust this folder first.'));
    }),
    c.registerCommand('fragua.ejecutar', () => task('run')),
    c.registerCommand('fragua.probar', () => task('test')),
    c.registerCommand('fragua.demostrar', () => task('prove')),
    c.registerCommand('fragua.reiniciar', restart),
  );
  restart();
}

function deactivate() {
  if (server && !server.dead) {
    server.tell('exit');
    server.p.stdin.end();
  }
}

module.exports = { activate, deactivate };
