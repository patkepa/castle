// Builds the brick mockup into one self-contained file, ../mockup.html.
// Reads the sample library, so every note on the wall opens. Run with: node docs/design/brick/src/build.mjs
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '../../../..');
const lib = join(root, 'examples/library');
const read = (name) => readFileSync(join(here, name), 'utf8');

/* ---- notes, newest first; the wall is laid in this order ---- */
const NOTES = [
  ['design', 'notes/design_principles', 'Notes', '14:02'],
  ['field', 'journal/2026-08-27_field_day', 'Journal', 'Yesterday'],
  ['august', 'notes/meeting_notes_august', 'Notes', 'Monday'],
  ['dictionary', 'projects/neighborhood_atlas/data_dictionary', 'Projects', 'Monday'],
  ['pocket', 'notes/pocket_garden_observation', 'Notes', 'Sunday'],
  ['compass', 'personal/weekly_compass', 'Personal', 'Sunday'],
  ['consent', 'notes/consent_and_care', 'Notes', '28 Aug'],
  ['kit', 'notes/interview_kit', 'Notes', '27 Aug'],
  ['third', 'notes/research/third_places', 'Notes', '26 Aug'],
  ['plan', 'projects/neighborhood_atlas/research_plan', 'Projects', '26 Aug'],
  ['bench', 'notes/harbor_bench_idea', 'Notes', '25 Aug'],
  ['wayfinding', 'notes/wayfinding_reference', 'Notes', '22 Aug'],
  ['tour', 'wiki/castle_feature_tour', 'Wiki', '20 Aug'],
  ['graph', 'wiki/graph_field_guide', 'Wiki', '20 Aug'],
  ['local', 'wiki/local_first_knowledge', 'Wiki', '18 Aug'],
  ['booth', 'projects/mobile_story_booth/mobile_story_booth', 'Projects', '14 Aug'],
  ['garden', 'projects/listening_garden/listening_garden', 'Projects', '27 Jun'],
  ['market', 'projects/night_market_signage/night_market_signage', 'Projects', '12 Jun'],
  ['atlas', 'projects/neighborhood_atlas/neighborhood_atlas', 'Projects', '9 Jun'],
  ['template', 'notes/field_note_template', 'Notes', '2 Jun'],
  ['welcome', 'notes/welcome', 'Notes', '1 Jun'],
  ['reflection', 'journal/2026-09-10_open_studio_reflection', 'Journal', '30 May'],
  ['walkable', 'playlists/fieldwork_inspiration/walkable_city', 'Playlists', '21 May'],
  ['vulnerability', 'playlists/fieldwork_inspiration/power_of_vulnerability', 'Playlists', '21 May'],
];
const byPath = Object.fromEntries(NOTES.map(([k, p]) => [p, 'note:' + k]));
const TASK = { synthesize_interviews: 'synth', review_data_model: 'model', prepare_open_studio: 'studio', confirm_accessible_venue: 'venue', prepare_listening_session: 'listen', publish_garden_recap: 'recap', explore_castle: 'explore' };
const PERSON = ['alex_morgan', 'jamie_chen', 'maya_singh', 'amara_okafor', 'noah_williams', 'elena_kowalska', 'sofia_rossi', 'leo_park', 'taylor_brooks', 'priya_nair', 'sam_rivera', 'quinn_reed'];

const esc = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
function where(path) {
  if (byPath[path]) return byPath[path];
  const name = path.split('/').pop();
  if (TASK[name]) return 'task:' + TASK[name];
  if (PERSON.includes(name)) return 'person:' + name.split('_')[0];
  if (path.startsWith('events/')) return 'tab:calendar';
  if (path.startsWith('canvas/')) return 'tab:canvas';
  return '';
}
const IMAGES = {};
function inline(s) {
  return esc(s)
    .replace(/\[\[([^\]|]+)\|([^\]]+)\]\]/g, (_, p, t) => `<a class="lk t" data-k="lk:${where(p)}" data-go="${where(p)}"><span>${t}</span></a>`)
    .replace(/\[([^\]]+)\]\((https?:[^)]+)\)/g, (_, t) => `<a class="lk">${t}</a>`)
    .replace(/(^|\s)(https?:\/\/[^\s]+)/g, (_, a, u) => `${a}<a class="lk">${u.replace(/^https?:\/\/(www\.)?/, '')}</a>`)
    .replace(/`([^`]+)`/g, '<code>$1</code>').replace(/\*\*([^*]+)\*\*/g, '<b>$1</b>').replace(/\*([^*]+)\*/g, '<em>$1</em>');
}
function markdown(src) {
  const out = []; const lines = src.split('\n'); let i = 0;
  while (i < lines.length) {
    const l = lines[i];
    if (!l.trim()) { i++; continue; }
    let m;
    if ((m = l.match(/^(#{1,3})\s+(.*)/))) { if (m[1].length > 1) out.push(`<h${m[1].length}>${inline(m[2])}</h${m[1].length}>`); i++; continue; }
    if ((m = l.match(/^!\[([^\]]*)\]\(([^)]+)\)/))) { IMAGES[m[2]] = 1; out.push(`<figure contenteditable="false" data-img="${m[2]}" aria-label="${esc(m[1])}"></figure>`); i++; continue; }
    if (/^\|/.test(l)) {
      const rows = []; while (i < lines.length && /^\|/.test(lines[i])) rows.push(lines[i++].replace(/\\\|/g, '\u0001'));
      const cells = (r) => (r.replace(/\[\[[^\]]+\]\]/g, (x) => x.replace('|', '\u0002')).slice(1).replace(/\|\s*$/, '')).split('|').map((c) => inline(c.trim().replace(/\u0002/g, '|').replace(/\u0001/g, '|')));
      out.push(`<table><thead><tr>${cells(rows[0]).map((c) => `<th>${c}</th>`).join('')}</tr></thead><tbody>${rows.slice(2).map((r) => `<tr>${cells(r).map((c) => `<td>${c}</td>`).join('')}</tr>`).join('')}</tbody></table>`); continue;
    }
    if (/^>/.test(l)) { let t = ''; while (i < lines.length && /^>/.test(lines[i])) t += lines[i++].replace(/^>\s?/, '') + ' '; out.push(`<blockquote>${inline(t.trim())}</blockquote>`); continue; }
    if (/^(\s*[-*]|\d+\.)\s/.test(l)) {
      const tag = /^\d/.test(l) ? 'ol' : 'ul'; const items = [];
      while (i < lines.length && lines[i].trim() && !/^#/.test(lines[i])) { if (/^(\s*[-*]|\d+\.)\s/.test(lines[i])) items.push(lines[i].replace(/^(\s*[-*]|\d+\.)\s+/, '')); else items[items.length - 1] += ' ' + lines[i].trim(); i++; }
      out.push(`<${tag}>${items.map((t) => { const c = t.match(/^\[([ x])\]\s+(.*)/); return c ? `<li class="ch${c[1] === 'x' ? ' on' : ''}">${inline(c[2])}</li>` : `<li>${inline(t)}</li>`; }).join('')}</${tag}>`); continue;
    }
    let t = ''; while (i < lines.length && lines[i].trim() && !/^(#|\||>|!\[|\s*[-*]\s|\d+\.\s)/.test(lines[i])) t += lines[i++].trim() + ' ';
    if (!t) { t = lines[i++]; }
    out.push(`<p>${inline(t.trim())}</p>`);
  }
  return out.join('');
}
const notes = NOTES.map(([k, path, c, when]) => {
  const raw = readFileSync(join(lib, path + '.md'), 'utf8'); const m = raw.match(/^---\n([\s\S]*?)\n---\n([\s\S]*)$/);
  const front = m ? m[1] : ''; const body = m ? m[2] : raw;
  const title = (front.match(/^title:\s*(.+)$/m)?.[1] ?? k).replace(/\s+—\s+/, ', ');
  const tags = (front.match(/^tags:\s*\[([^\]]*)\]/m)?.[1] ?? [...front.matchAll(/^\s+-\s+([a-z-]+)$/gm)].map((x) => x[1]).join(', ')).split(',').map((s) => s.trim()).filter(Boolean);
  const html = markdown(body);
  const plain = (html.match(/<p>([\s\S]*?)<\/p>/g) ?? []).map((p) => p.replace(/<[^>]+>/g, '')).filter((p) => !/^\S+\.\S+\/\S*$/.test(p)).join(' ').replace(/&lt;/g, '<').replace(/&amp;/g, '&');
  const links = [...html.matchAll(/data-go="([a-z]+:[a-z]+)"/g)].map((x) => x[1]);
  return { k, t: title, c, when, w: body.split(/\s+/).length, tags, html, ex: plain.slice(0, 260), img: html.match(/data-img="([^"]+)"/)?.[1] ?? '', links: [...new Set(links)] };
});

/* ---- photos, shrunk to what the mockup shows ---- */
mkdirSync(join(here, 'img'), { recursive: true });
const photos = {};
for (const p of Object.keys(IMAGES)) {
  const small = join(here, 'img', p.split('/').pop());
  if (!existsSync(small)) execFileSync('cwebp', ['-quiet', '-q', '58', '-resize', '1100', '0', join(lib, p), '-o', small]);
  photos[p] = 'data:image/webp;base64,' + readFileSync(small).toString('base64');
}

/* ---- fonts and the fortress ---- */
const faces = [['CT', 400, 'text-400'], ['CT', 500, 'text-500'], ['CT', 600, 'text-600'], ['CH', 600, 'head-600'], ['CD', 700, 'show-700'], ['CV1', 400, 'v1'], ['CV2', 400, 'v2'], ['CV3', 400, 'v3'], ['CV4', 400, 'v4'], ['CC', 400, 'code-400']];
const fonts = faces.map(([f, w, n]) => `@font-face{font-family:${f};font-weight:${w};font-display:block;src:url(data:font/woff2;base64,${readFileSync(join(here, 'fonts', n + '.woff2')).toString('base64')}) format("woff2")}`).join('\n');
const icon = readFileSync(join(root, 'resources/app-icons/castle.svg'), 'utf8');
const fort = [...icon.matchAll(/<path([^>]*?)\sd="([^"]+)"/g)].map(([, a, d]) => [d.replace(/\s+/g, ' '), /evenodd/.test(a) ? 1 : 0]);
if (fort.length !== 10) throw new Error(`expected 10 fortress shapes, found ${fort.length}`);

const script = [`const FORT=${JSON.stringify(fort)};`, `const NOTES=${JSON.stringify(notes)};`, `const PHOTO=${JSON.stringify(photos)};`, ...['data.js', 'engine.js', 'views.js', 'acts.js'].map(read)].join('\n').replace(/<\/script/g, '<\\/script');
const html = read('index.src.html').replace('/*FONTS*/', () => fonts).replace('/*STYLE*/', () => read('look.css')).replace('/*SCRIPT*/', () => script);
const out = join(here, '../mockup.html');
writeFileSync(out, html);
console.log(`${out}  ${(html.length / 1024).toFixed(0)} KB, ${notes.length} notes`);
