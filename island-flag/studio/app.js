import { $, api, button, clearImages, dialog, el, hint, icon, label, report,
  row, save, section, select, setImage, title } from './controls.js';
import { blank, initialDesign, library, renderCloth, renderLayers, renderPalette } from './layers.js';
import { bindDrag, properties } from './designer.js';

const undo = [], redo = [];
const state = {
  design: initialDesign(), selected: 'eagle', catalogue: {motifs:[]}, profile:'original',
  record, change, refresh, preview,
  select(id) {
    state.selected = id;
    renderLayers(state);
    properties(state);
  }
};
let revision = 0;

function snapshot() {
  return {design:structuredClone(state.design), selected:state.selected};
}

function record() {
  undo.push(snapshot());
  if (undo.length > 48) undo.shift();
  redo.length = 0;
}

function change(update) {
  record();
  update();
  refresh();
}

function restore(from, to) {
  if (!from.length) return;
  to.push(snapshot());
  Object.assign(state,from.pop());
  refresh();
}

function load(design) {
  change(() => {
    state.design = design;
    state.selected = design.layers.at(-1)?.id;
  });
}

function sizeName() {
  const field = $('#name');
  field.style.width = Math.min(42,Math.max(8,field.value.length+2)) + 'ch';
}

function refresh() {
  revision++;
  for (const picked of document.querySelectorAll('#suggestions button[aria-pressed=true]')) {
    picked.setAttribute('aria-pressed','false');
  }
  $('#undo').disabled = !undo.length;
  $('#redo').disabled = !redo.length;
  $('#name').value = state.design.name;
  sizeName();
  renderLayers(state);
  renderPalette(state);
  renderCloth(state);
  properties(state);
  preview();
}

function fitCanvas() {
  const {width,height} = state.design;
  const ratio = state.profile === 'explorer' ? 1.8 : width / height;
  const canvas = $('#canvas');
  const w = Math.min(canvas.clientWidth,canvas.clientHeight * ratio);
  $('#frame').style.width = w + 'px';
  $('#frame').style.height = w/ratio + 'px';
  $('#dimensions').textContent = state.profile === 'explorer' ? '1440 × 800 px' : width + ' × ' + height + ' units';
}

let activePreview, queued, displayTimer;
function preview(dragging = false) {
  fitCanvas();
  clearTimeout(queued);
  if (dragging && activePreview) {
    queued = setTimeout(() => preview(true), 35);
    return;
  }
  activePreview?.abort();
  const pending = new AbortController();
  activePreview = pending;
  const {design,profile} = state;
  const width = dragging ? 360 : Math.min(1200,Math.max(540,Math.round($('#frame').clientWidth * 1.25)));
  clearTimeout(displayTimer);
  displayTimer = setTimeout(() => { $('#dimensions').textContent = 'Rendering…'; }, 180);
  api('png', {design, profile, width}, pending.signal).then(blob => {
    if (pending.signal.aborted) return;
    $('#preview-error').hidden = true;
    for (const id of ['preview','medium','small']) setImage($('#' + id),blob);
  }).catch(error => {
    if (pending.signal.aborted) return;
    $('#preview-error').textContent = error.message + ' Undo or adjust the design.';
    $('#preview-error').hidden = false;
  }).finally(() => {
    if (activePreview !== pending) return;
    clearTimeout(displayTimer);
    activePreview = null;
    fitCanvas();
  });
}

function profile(value) {
  state.profile = value;
  for (const id of ['original','explorer']) $('#' + id).setAttribute('aria-pressed',String(id === value));
  preview();
}

function toggle(id, className) {
  const control = $('#' + id);
  control.onclick = () => {
    const enabled = control.getAttribute('aria-pressed') !== 'true';
    control.setAttribute('aria-pressed',String(enabled));
    if (className) $('.workbench').classList.toggle(className,enabled);
  };
}

const seed = () => crypto.getRandomValues(new Uint32Array(1))[0];
let dealing;
async function suggestions() {
  if (!$('#generate-form').reportValidity()) return;
  const request = {
    country:$('#country').value.trim(), seed:$('#seed').valueAsNumber, role:$('#role').value,
    style:$('#style').value, complexity:$('#detail').valueAsNumber
  };
  dealing?.abort();
  const pending = new AbortController();
  dealing = pending;
  const tray = $('#suggestions');
  tray.setAttribute('aria-busy','true');
  try {
    const designs = await api('suggestions',{request}, pending.signal);
    const thumbs = await Promise.all(designs.map(design =>
      api('png',{design,profile:'explorer',width:270},pending.signal)));
    if (pending.signal.aborted) return;
    clearImages(tray);
    tray.replaceChildren(...designs.map((choice,i) => {
      const image = el('img',{alt:choice.name + ' · ' + (i+1)});
      setImage(image,thumbs[i]);
      const pick = button('', () => {
        // Role changes regenerate the first suggestion from this exact family.
        $('#seed').value = choice.seed;
        load(structuredClone(choice));
        for (const id of ['preview','medium','small']) setImage($('#' + id),thumbs[i]);
        for (const b of tray.children) b.setAttribute('aria-pressed', String(b === pick));
      }, '');
      pick.title = choice.name + ' · ' + choice.seed;
      pick.append(image);
      return pick;
    }));
  } catch (error) {
    if (!pending.signal.aborted) report(error);
  } finally {
    if (!pending.signal.aborted) tray.setAttribute('aria-busy','false');
  }
}

async function shuffle() {
  const version = revision;
  $('#shuffle').disabled = true;
  try {
    const result = await api('shuffle',{design:state.design,seed:seed()});
    if (version === revision) load(result);
  } catch (error) { report(error); }
  finally { $('#shuffle').disabled = false; }
}

const fileBase = name => name.replace(/[\\/:*?"<>|\x00-\x1F]/g,'-').trim() || 'flag';
async function saveDesign() {
  try {
    const design = await api('validate',{design:state.design});
    const data = JSON.stringify(design,null,2);
    const file = new Blob([data],{type:'application/json'});
    if (file.size > 16 * 1024 * 1024) throw new Error('Design exceeds 16 MiB. Remove unused drawings or simplify the artwork.');
    save(file, fileBase(design.name) + '.json');
  } catch (error) {report(error);}
}

async function openDesign(file) {
  if (!file) return;
  const version = revision;
  try {
    if (file.size > 16 * 1024 * 1024) throw new Error('Design files must be smaller than 16 MiB.');
    const design = JSON.parse(await file.text(), (key,value,context) =>
      key === 'seed' && typeof value === 'number' && !Number.isSafeInteger(value)
        ? context?.source ?? String(value) : value);
    const result = await api('validate',{design});
    if (version === revision) load(result);
  } catch (error) {report(error);}
}

function exportDialog() {
  const content = dialog('Export flag');
  const file = fileBase(state.design.name);
  const options = [
    ['Original SVG', 'svg', 'original', '.svg'],
    ['Ship SVG · 9∶5', 'svg', 'explorer', '.ship.svg'],
    ['Ship texture · 1440 × 800 PNG', 'png', 'explorer', '.ship.png'],
  ];
  const list = section();
  for (const [text,operation,profile,suffix] of options) {
    const download = button(text, async () => {
      download.disabled = true;
      try {
        const blob = await api(operation, {design:state.design, profile});
        save(blob,file + suffix);
      } catch (error) {report(error);}
      finally { download.disabled = false; }
    }, operation === 'png' ? 'primary' : 'outline');
    download.prepend(icon('download'));
    list.append(download);
  }
  content.append(list,hint('Use Save for an editable JSON design with its imported artwork included.'));
}

function importDialog() {
  const content = dialog('Import SVG');
  const input = el('input',{type:'file', accept:'.svg,image/svg+xml'});
  const trim = el('input',{type:'checkbox'}), split = el('input',{type:'checkbox'});
  const trimOption = el('label',{className:'check-label'},trim,'Trim transparent margins');
  const splitOption = el('label',{className:'check-label'},split,'Split top-level groups into layers');
  const proof = el('img',{className:'proof',alt:'Imported design on ship cloth',hidden:true});
  const apply = button('Use design', () => {
    if (!draft) return;
    load(draft);
    $('#modal').close();
    profile('explorer');
  },'primary');
  apply.disabled = true;
  const mode = select({flag:'Whole flag', emblem:'Add as an emblem'},'flag',() => {
    fit.value = mode.value === 'flag' ? 'hoist' : 'contain';
    convert();
  });
  const fit = select({hoist:'Fit at hoist',contain:'Fit in centre',cover:'Fill and crop'},'hoist',convert);
  let draft, active;
  async function convert() {
    const whole = mode.value === 'flag';
    splitOption.hidden = !whole;
    trimOption.hidden = whole;
    const file = input.files[0];
    active?.abort();
    active = new AbortController();
    const {signal} = active;
    apply.disabled = true;
    proof.hidden = true;
    $('#modal-error').hidden = true;
    if (!file) return;
    try {
      if (file.size > 2 * 1024 * 1024) throw new Error('SVG files must be smaller than 2 MiB.');
      const svg = new TextDecoder('utf-8',{fatal:true}).decode(await file.arrayBuffer());
      const args = {svg, mode:mode.value, name:file.name.replace(/\.svg$/i,'')};
      if (!whole) args.design = state.design;
      if (!whole && trim.checked) args.trim = true;
      if (whole && split.checked) args.split = true;
      const next = await api('import',args,signal);
      const incoming = whole ? next.layers : next.layers.slice(-1);
      for (const {shape} of incoming) {
        if (shape.kind === 'vector') shape.fit = fit.value;
      }
      const image = await api('png',{design:next,profile:'explorer',width:720},signal);
      if (signal.aborted || !proof.isConnected) return;
      draft = next;
      setImage(proof,image);
      proof.hidden = false;
      apply.disabled = false;
    } catch (error) {
      if (!signal.aborted && proof.isConnected) report(error);
    }
  }
  input.onchange = split.onchange = trim.onchange = convert;
  content.append(section(label('SVG drawing',input),row(label('Use as', mode),label('Fit',fit)),
    trimOption,splitOption),hint('Preview on the 9∶5 ship cloth. You can edit colour links after importing.'),
    proof,el('div',{className:'actions'},button('Cancel',()=>$('#modal').close()),apply));
  convert();
}

function keyboard(event) {
  if ($('#modal').open) return;
  const key = event.key.toLowerCase();
  const command = event.metaKey || event.ctrlKey;
  if (command && key === 's') {
    event.preventDefault();
    $('#name').blur();
    saveDesign();
  }
  if (event.target.matches('input,select,textarea')) return;
  if (command && key === 'z') {
    event.preventDefault();
    $(event.shiftKey ? '#redo' : '#undo').click();
  }
  if (key === 'delete' || key === 'backspace') {
    event.preventDefault();
    $('#layer-tools button:last-child').click();
  }
}

async function start() {
  for (const node of document.querySelectorAll('[data-icon]')) node.prepend(icon(node.dataset.icon));
  $('#modal').onclose = () => {
    clearImages($('#modal'));
    $('#modal-content').replaceChildren();
  };
  $('#close').onclick = () => $('#modal').close();
  $('#name').oninput = sizeName;
  $('#name').onchange = () => change(() => { state.design.name = $('#name').value.trim() || 'Untitled'; });
  $('#undo').onclick = () => restore(undo,redo);
  $('#redo').onclick = () => restore(redo,undo);
  $('#save').onclick = saveDesign;
  $('#open').onclick = () => $('#json-file').click();
  $('#json-file').onchange = event => {
    openDesign(event.target.files[0]);
    event.target.value = '';
  };
  $('#new').onclick = () => load(blank());
  $('#add').onclick = () => library(state);
  $('#import').onclick = importDialog;
  $('#export').onclick = exportDialog;
  $('#shuffle').onclick = shuffle;
  $('#original').onclick = () => profile('original');
  $('#explorer').onclick = () => profile('explorer');
  toggle('flip','back-face');
  toggle('snap');
  toggle('backdrop','dark');
  bindDrag(state);
  document.addEventListener('keydown',keyboard);
  new ResizeObserver(fitCanvas).observe($('#canvas'));
  state.catalogue = await api('catalogue');
  for (const id of ['role','style']) {
    for (const value of state.catalogue[id+'s']) $('#' + id).add(new Option(title(value),value));
  }
  $('#generate-form').onsubmit = event => {event.preventDefault(); suggestions();};
  $('#generate-form').onchange = suggestions;
  $('#roll').onclick = () => { $('#seed').value = seed(); suggestions(); };
  refresh();
  suggestions();
}

start().catch(report);
