import { $, action, api, button, dialog, el, heading, hex, hint, icon, label,
  number, report, row, section, select, swatch, title } from './controls.js';

export function layer(id, shape, paints = [], values = {}) {
  return {id, shape, paints, x: .5, y: .5, w: 1, h: 1, rotation: 0,
          mirror: false, visible: true, locked: false, ...values};
}

export function blank() {
  return {
    schema: 1, name: 'Untitled', width: 9, height: 5, outline: 'rectangle', cut: .2,
    palette: {ground: '#123454', light: '#FFF1CB', accent: '#AC2E3A', shadow: '#102237', gold: '#F3BF53'},
    locked_colors: [], assets: {}, seed: 0, country: '', role: '',
    layers: [layer('field', {kind: 'field'}, ['ground'])]
  };
}

export function initialDesign() {
  const design = blank();
  design.name = 'The Gilded Strait';
  design.layers.push(
    layer('cross', {kind:'cross', variant:'upright', thickness:.14, offset:.5, border:.025}, ['accent', 'gold']),
    layer('rim', {kind:'disc'}, ['gold'], {h:.84}),
    layer('roundel', {kind:'disc'}, ['light'], {h:.8}),
    layer('eagle', {kind:'motif', motif:'double-eagle', parts:{}},
      ['shadow','gold','light','accent'], {w:.4, h:.71})
  );
  return design;
}

// Entries retain references into the editable tree, including the immediate sibling list.
export function entries(layers, parents = []) {
  return layers.flatMap((item, index) => {
    const entry = {item, index, layers, parents, inherited: parents.some(p => p.locked)};
    return item.shape.kind === 'group' ?
      [entry, ...entries(item.shape.layers, [...parents, item])] : [entry];
  });
}

export const current = state => entries(state.design.layers).find(e => e.item.id === state.selected);
export const paint = (design, key) => Object.hasOwn(design.palette, key) ? design.palette[key] : key;
export const layerName = item => {
  const shape = item.shape;
  if (shape.kind === 'motif') return title(shape.motif);
  if (shape.kind === 'vector') return 'SVG artwork';
  if (shape.kind === 'cross') return title(shape.variant) + ' cross';
  return title(item.id);
};

function unique(existing, base) {
  let n = 1;
  while (existing.has(base + '-' + n)) n++;
  const name = base + '-' + n;
  existing.add(name);
  return name;
}

function freshLayer(design, kind, motif) {
  const keys = Object.keys(design.palette);
  const slot = (name, index, fallback) => keys.includes(name) ? name : keys[index] || fallback;
  const ground = slot('ground', 0, '#15334B');
  const light = slot('light', 1, '#FFF0CB');
  const accent = slot('accent', 2, '#AF3031');
  const gold = slot('gold', 4, '#F7C45E');
  const id = unique(new Set(entries(design.layers).map(e => e.item.id)), motif || kind);
  switch (kind) {
    case 'motif':
      return layer(id, {kind, motif, parts:{}}, [light, gold, accent, ground], {w:.4, h:.62});
    case 'cross':
      return layer(id, {kind, variant:'upright', thickness:.14, border:.02, offset:.5}, [accent, light]);
    case 'bands':
      return layer(id, {kind, direction:'horizontal', weights:[1,1,1]}, [ground, light, accent]);
    case 'check':
      return layer(id, {kind, columns:8, rows:5, diamond:false}, [ground, light]);
    case 'group':
      return layer(id, {kind, clip:'rectangle', layers:[]});
    case 'disc':
      return layer(id, {kind}, [light], {h:.65});
    default:
      return layer(id, {kind:'field'}, [ground], {x:.25, y:.25, w:.5, h:.5});
  }
}

function addLayer(state, item, inGroup) {
  const {design, change} = state;
  const parent = current(state);
  change(() => {
    if (inGroup && parent?.item.shape.kind === 'group') parent.item.shape.layers.push(item);
    else design.layers.push(item);
    state.selected = item.id;
  });
  $('#modal').close();
}

// Render the catalogue in one request. Reuse its bitmap on later visits.
let catalogueBitmap;
const cells = 5, tile = 120;
async function sprite(motifs) {
  const design = blank();
  design.width = cells;
  design.height = Math.ceil(motifs.length / cells);
  design.layers = motifs.map(({id},i) => layer(id, {kind:'motif', motif:id, parts:{}},
    ['ground','gold','light','accent'], {
      x:(i%cells+.5)/cells, y:(Math.floor(i/cells)+.5)/design.height, w:1/cells,h:1/design.height
    }));
  return createImageBitmap(await api('png',{design,profile:'original',width:tile*cells}));
}

export async function library(state, inGroup = false) {
  const content = dialog(inGroup ? 'Add to group' : 'Add a layer', true);
  const shapes = el('div', {className:'catalog'});
  const motifs = el('div', {className:'catalog'});
  const choose = (kind, name) => addLayer(state, freshLayer(state.design, kind, name), inGroup);
  for (const [kind, name] of Object.entries({field:'Panel', bands:'Bands', cross:'Cross', disc:'Disc', check:'Checks', group:'Group'})) {
    const item = button(name, () => choose(kind), '');
    item.prepend(icon(kind));
    shapes.append(item);
  }
  content.append(heading('Geometry'), shapes, heading('Heraldry'), motifs);
  const canvases = state.catalogue.motifs.map(({id}) => {
    const item = button(title(id), () => choose('motif', id), '');
    const canvas = el('canvas', {width:tile,height:tile});
    item.prepend(canvas);
    motifs.append(item);
    return canvas;
  });
  try {
    catalogueBitmap ??= await sprite(state.catalogue.motifs);
    canvases.forEach((canvas,i) => {
      const x = i%cells * tile, y = Math.floor(i/cells) * tile;
      canvas.getContext('2d').drawImage(catalogueBitmap,x,y,tile,tile,0,0,tile,tile);
    });
  } catch (error) { if (motifs.isConnected) report(error); }
}

function copy(state, entry) {
  const {item, index, layers} = entry;
  const clone = structuredClone(item);
  const ids = new Set(entries(state.design.layers).map(e => e.item.id));
  for (const child of entries([clone])) child.item.id = unique(ids, child.item.shape.kind);
  clone.locked = false;
  layers.splice(index + 1, 0, clone);
  state.selected = clone.id;
}

function move({index, layers}, offset) {
  const [item] = layers.splice(index, 1);
  layers.splice(index + offset, 0, item);
}

function remove(state, {layers, index, parents}) {
  const removed = layers.splice(index, 1);
  // A duplicated emblem may still refer to the same embedded drawing.
  const used = new Set(entries(state.design.layers).map(({item}) => item.shape.asset));
  for (const {item: {shape}} of entries(removed)) {
    if (shape.kind === 'vector' && !used.has(shape.asset)) delete state.design.assets[shape.asset];
  }
  state.selected = (layers[index] || layers[index - 1] || parents.at(-1))?.id;
}

function groupBelow(state, {layers, index}) {
  const group = freshLayer(state.design, 'group');
  group.shape.layers = layers.splice(index - 1, 2, group);
  state.selected = group.id;
}

export function subtreeLocked(item) {
  return item.locked || (item.shape.kind === 'group' && item.shape.layers.some(subtreeLocked));
}

export function renderLayers(state) {
  const {design, change} = state;
  const list = $('#layers');
  list.replaceChildren();
  for (const {item, parents, inherited} of entries(design.layers).reverse()) {
    const selected = item.id === state.selected;
    const marker = el('span', {className: 'layer-mark'}, icon(item.shape.kind));
    marker.style.backgroundColor = paint(design, item.paints[0]) || '#EAE5D8';
    marker.firstChild.style.color = '#fff';
    marker.firstChild.style.mixBlendMode = 'difference';
    const name = el('span', {}, layerName(item));
    const pick = button('', () => state.select(item.id), 'pick');
    pick.title = item.id;
    pick.append(marker, name);
    pick.setAttribute('aria-pressed', String(selected));
    if (!item.visible) pick.classList.add('hidden');
    const toggle = (name, symbol, key, disabled) =>
      action(name, symbol, () => change(() => { item[key] = !item[key]; }), disabled);
    const line = el('div', {className: selected ? 'layer selected' : 'layer'}, pick,
      toggle(item.visible ? 'Hide layer' : 'Show layer', item.visible ? 'eye' : 'hidden', 'visible', inherited || subtreeLocked(item)),
      toggle(item.locked ? 'Unlock layer' : 'Lock layer', item.locked ? 'lock' : 'unlock', 'locked', inherited));
    line.style.marginLeft = Math.min(5, parents.length) * 12 + 'px';
    list.append(line);
  }
  if (!list.childElementCount) list.append(el('p',{className:'empty'}, 'Add a layer or import an SVG.'));
  const entry = current(state);
  const locked = !entry || entry.inherited || subtreeLocked(entry.item);
  const cannotMove = delta => locked || !entry.layers[entry.index+delta] || subtreeLocked(entry.layers[entry.index+delta]);
  $('#layer-tools').replaceChildren(
    action('Bring forward', 'up', () => change(() => move(entry, 1)), cannotMove(1)),
    action('Send backward', 'down', () => change(() => move(entry, -1)), cannotMove(-1)),
    action('Duplicate layer', 'duplicate', () => change(() => copy(state, entry)), !entry || entry.inherited),
    action('Group with layer below', 'group', () => change(() => groupBelow(state, entry)), cannotMove(-1) || entry.parents.length >= 8),
    action('Remove layer', 'delete', () => change(() => remove(state, entry)), locked)
  );
}

function editSlot(state, key) {
  const {design, change} = state;
  const content = dialog(key ? 'Edit colour' : 'New palette colour');
  const name = el('input', {value:key || '', maxLength:48, disabled: !!key, placeholder:'e.g. Copper'});
  let value = design.palette[key] || '#B05833';
  const colour = row();
  const update = next => {
    value = next;
    colour.replaceChildren(swatch(value, 'Choose colour', update), label('Hex', hex(value, 'Palette', update)));
  };
  update(value);
  const apply = () => {
    const id = name.value.trim();
    if (!id || id.startsWith('#') || id.length > 48 || (!key && Object.hasOwn(design.palette, id))) {
      report('Choose a unique colour name without a leading #.');
      return;
    }
    change(() => { design.palette = {...design.palette, [id]:value}; });
    $('#modal').close();
  };
  content.append(section(label('Name', name), colour),
    el('div', {className:'actions'}, button('Apply', apply, 'primary')));
}

export function renderPalette(state) {
  const {design, change} = state;
  const palette = $('#palette');
  palette.replaceChildren();
  for (const [key, color] of Object.entries(design.palette)) {
    const locked = design.locked_colors.includes(key);
    const toggle = action((locked ? 'Unlock ' : 'Lock ') + key + ' during shuffle',
      locked ? 'lock' : 'unlock', () => change(() => {
        if (locked) design.locked_colors = design.locked_colors.filter(k => k !== key);
        else design.locked_colors.push(key);
      }));
    toggle.setAttribute('aria-pressed', String(locked));
    const edit = button(title(key), () => editSlot(state,key), 'label');
    edit.title = 'Edit ' + key + ' · ' + color;
    palette.append(el('div', {className:'linked'},
      swatch(color, key + ' · ' + color, c => change(() => { design.palette[key] = c; })),
      edit, toggle));
  }
  if (!palette.childElementCount) palette.append(hint('Add a colour to link several layers.'));
  $('#add-color').onclick = () => editSlot(state);
}

export function renderCloth({design, change}) {
  const field = key => value => change(() => { design[key] = value; });
  const dimension = key => value => {
    const ratio = key === 'width' ? value / design.height : design.width / value;
    if (ratio < .05 || ratio > 20) {
      report('Keep the aspect ratio between 1:20 and 20:1.');
      return renderCloth({design, change});
    }
    field(key)(value);
  };
  const outline = select(['rectangle','swallowtail','pennant','triple'], design.outline, field('outline'));
  $('#cloth').replaceChildren(label('Outline', outline),
    row(number('Width', design.width, .001, 1e6, dimension('width')),
        number('Height', design.height, .001, 1e6, dimension('height'))));
  if (['swallowtail','triple'].includes(design.outline)) {
    $('#cloth').append(number('Cut depth (%)', design.cut * 100, 0, 90, value => field('cut')(value/100)));
  }
}
