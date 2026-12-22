// Smoke test over stdio. Usage: node tests/smoke.mjs <path-to-exe>
// The test creates a temporary notebook, calls most tools, and then deletes the notebook.
import { spawn } from 'node:child_process';

const p = spawn(process.argv[2], [], { stdio: ['pipe', 'pipe', 'inherit'] });
let buf = '', id = 0;
const wait = {};
p.stdout.on('data', (d) => {
  buf += d;
  let i;
  while ((i = buf.indexOf('\n')) >= 0) {
    const line = buf.slice(0, i);
    buf = buf.slice(i + 1);
    try { const m = JSON.parse(line); if (wait[m.id]) wait[m.id](m); } catch {}
  }
});
const rpc = (method, params) => new Promise((r) => { const n = ++id; wait[n] = r; p.stdin.write(JSON.stringify({ jsonrpc: '2.0', id: n, method, params }) + '\n'); });
const call = async (name, args = {}) => {
  const m = await rpc('tools/call', { name, arguments: args });
  const r = m.result;
  if (m.error || !r) return { error: true, text: 'JSON-RPC error: ' + JSON.stringify(m.error ?? m) };
  return { error: !!r.isError, text: r.content?.[0]?.text ?? JSON.stringify(r) };
};
const check = (label, ok, extra = '') => { console.log((ok ? 'PASS ' : 'FAIL ') + label + (extra ? ' - ' + extra : '')); if (!ok) process.exitCode = 1; };

await rpc('initialize', { protocolVersion: '2024-11-05', capabilities: {}, clientInfo: { name: 'smoke', version: '1' } });
p.stdin.write(JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' }) + '\n');

const tools = (await rpc('tools/list', {})).result.tools.map((t) => t.name);
check('tools/list', tools.length >= 10, tools.join(','));
const info = await call('server_info');
check('server_info', !info.error && info.text.includes('"authenticated": true'), info.text.replace(/\s+/g, ' '));

const title = 'rs-mcp-smoke-' + Date.now();
const created = await call('notebook_create', { title });
check('notebook_create', !created.error, created.text.slice(0, 80));
const nb = JSON.parse(created.text).id;
try {
  const src = await call('source_add_text', { notebook: nb, title: 'Colors', text: 'The secret word is pineapple.' });
  check('source_add_text', !src.error, src.text.replace(/\s+/g, ' ').slice(0, 100));
  const { writeFileSync, mkdtempSync } = await import('node:fs');
  const { tmpdir } = await import('node:os');
  const f = mkdtempSync(tmpdir() + '/rsmcp-') + '/notes.txt';
  writeFileSync(f, 'The capital of Atlantis is Poseidonia.');
  const up = await call('source_add_file', { notebook: nb, path: f });
  check('source_add_file', !up.error, up.text);
  const url = await call('source_add_url', { notebook: nb, url: 'https://example.com/' });
  check('source_add_url', !url.error, url.text.replace(/\s+/g, ' ').slice(0, 100));
  let ready = false;
  for (let i = 0; i < 15 && !ready; i++) {
    await new Promise((r) => setTimeout(r, 2000));
    const list = (await call('source_list', { notebook: nb })).text;
    ready = (list.match(/"ready"/g) || []).length >= 3 && !list.includes('"processing"');
  }
  check('source ready', ready);
  const ans = await call('chat_ask', { notebook: nb, question: 'What is the secret word?' });
  check('chat_ask', !ans.error && /pineapple/i.test(ans.text), ans.text.slice(0, 80).replace(/\s+/g, ' '));
  const j = (r) => { try { return JSON.parse(r.text); } catch { return null; } };
  const desc = await call('notebook_describe', { notebook: nb });
  check('notebook_describe', !desc.error && (j(desc)?.summary || '').length > 0);
  const sd = await call('source_describe', { notebook: nb, source: 'Colors' });
  check('source_describe', !sd.error && (j(sd)?.summary || '').length > 0);
  const rd = await call('source_read', { notebook: nb, source: 'Colors' });
  check('source_read', !rd.error && /pineapple/.test(rd.text));
  const se = await call('source_search', { notebook: nb, query: 'secret word', limit: 3 });
  check('source_search', !se.error && /pineapple/.test(se.text));
  const fr = await call('source_freshness', { notebook: nb, source: 'Colors' });
  check('source_freshness', !fr.error && j(fr)?.fresh === true);
  const apd = await call('source_append', { notebook: nb, source: 'Colors', text: 'Appended line.' });
  check('source_append', !apd.error, apd.text);
  const ns = await call('note_save', { notebook: nb, title: 'T1', content: 'first' });
  check('note_save', !ns.error, ns.text.replace(/\s+/g, ' '));
  const rep = await call('note_save', { notebook: nb, note: 'T1', title: 'T2', content: 'second' });
  check('note_save replace needs confirm', rep.text.startsWith('needs_confirmation'));
  await call('note_save', { notebook: nb, note: 'T1', title: 'T2', content: 'second', confirm: true });
  const nl = await call('note_list', { notebook: nb });
  check('note_list', /"T2"/.test(nl.text) && /second/.test(nl.text));
  const nd = await call('note_delete', { notebook: nb, note: 'T2', confirm: true });
  check('note_delete', !nd.error && !(await call('note_list', { notebook: nb })).text.includes('T2'));
  const cc = await call('chat_configure', { notebook: nb, goal: 'learning_guide', response_length: 'shorter' });
  check('chat_configure', !cc.error);
  const ch = await call('chat_history', { notebook: nb });
  check('chat_history', /pineapple/i.test(ch.text));
  const lc = await call('label_create', { notebook: nb, name: 'Alpha' });
  const le = await call('label_edit', { notebook: nb, label: 'Alpha', new_name: 'Beta', add_sources: ['Colors'] });
  check('label_create/edit', !lc.error && !le.error && /Beta/.test(le.text) && /source_ids/.test(le.text));
  const ld = await call('label_delete', { notebook: nb, label: 'Beta', confirm: true });
  check('label_delete', !ld.error);
  const cs = await call('chat_start', { notebook: nb, question: 'Name one color' });
  const tid = j(cs)?.task_id;
  let cst;
  for (let i = 0; i < 45; i++) { await new Promise((r) => setTimeout(r, 2000)); cst = j(await call('chat_status', { task: tid })); if (cst?.status !== 'running') break; }
  check('chat_start/status', cst?.status === 'done' && (cst.answer || '').length > 0, JSON.stringify(cst).slice(0, 200));
  const cx = await call('cross_notebook_query', { question: 'Say hi in one word', notebooks: [nb] });
  check('cross_notebook_query', !cx.error && /"answer"/.test(cx.text));
  const ss = await call('share_status', { notebook: nb });
  check('share_status', j(ss)?.users?.[0]?.permission === 'owner');
  const col = await call('collection_create', { name: title + '-col', notebooks: [nb] });
  const colId = j(col)?.id;
  check('collection_create', !col.error && !!colId, col.text.replace(/\s+/g, ' ').slice(0, 80));
  if (colId) {
    const ce = await call('collection_edit', { collection: colId, new_name: title + '-col2' });
    check('collection_edit', /col2/.test(ce.text) && ce.text.includes(nb));
    const cd = await call('collection_delete', { collection: colId, confirm: true });
    check('collection_delete', !cd.error);
  }
  if (process.env.RESEARCH) {
    await call('research_start', { notebook: nb, query: 'example domain', mode: 'fast' });
    let rs;
    for (let i = 0; i < 30; i++) { await new Promise((r) => setTimeout(r, 4000)); rs = j(await call('research_status', { notebook: nb })); if (rs?.status === 'completed') break; }
    check('research completed', rs?.status === 'completed', rs?.status);
    const ri = await call('research_import', { notebook: nb });
    check('research_import', !ri.error, ri.text.replace(/\s+/g, ' '));
  }
  if (process.env.STUDIO) {
    // This step uses studio quota. It makes one briefing doc.
    const gen = await call('studio_generate', { notebook: nb, kind: 'report', report_format: 'briefing_doc' });
    check('studio_generate', !gen.error, gen.text.replace(/\s+/g, ' ').slice(0, 100));
    let done = false;
    for (let i = 0; i < 40 && !done; i++) {
      await new Promise((r) => setTimeout(r, 5000));
      done = (await call('studio_status', { notebook: nb })).text.includes('"completed"');
    }
    check('studio completed', done);
    const dir = (await import('node:os')).tmpdir();
    const dl = await call('studio_download', { notebook: nb, artifact: 'Briefing', path: dir });
    check('studio_download', !dl.error && /saved \d+ bytes/.test(dl.text), dl.text);
    const sdel = await call('studio_delete', { notebook: nb, artifact: 'Briefing', confirm: true });
    check('studio_delete', !sdel.error, sdel.text);
  }
  const ren = await call('notebook_rename', { notebook: nb, title: title + '-renamed' });
  check('notebook_rename', !ren.error);
  const prev = await call('notebook_delete', { notebook: nb });
  check('delete needs confirm', prev.text.startsWith('needs_confirmation'));
} finally {
  const del = await call('notebook_delete', { notebook: nb, confirm: true });
  check('notebook_delete', !del.error, del.text);
}
p.kill();
process.exit();
