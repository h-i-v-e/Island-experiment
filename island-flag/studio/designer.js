import { $, action, button, el, heading, hex, hint, label, number, report,
  row, section, select, swatch, title } from './controls.js';
import { current, layerName, library, paint, subtreeLocked } from './layers.js';

function set(state, target, key) {
  return value => state.change(() => { target[key] = value; });
}

function parameters(state, item) {
  const {shape} = item;
  const edit = key => set(state, shape, key);
  const choice = (name, key, values) => label(name, select(values, shape[key], edit(key)));
  const fraction = (name, key, min, max) =>
    number(name, shape[key]*100, min, max, v => edit(key)(v/100));
  switch (shape.kind) {
    case 'motif': {
      const ids = state.catalogue.motifs.map(m => m.id);
      const options = state.catalogue.motifs.find(m => m.id === shape.motif)?.options || {};
      const fields = Object.entries(options).map(([key, values]) => label(title(key),
        select(values, shape.parts[key] ?? values[0], set(state, shape.parts, key))));
      const form = section(label('Emblem', select(ids, shape.motif, motif =>
        state.change(() => { shape.motif = motif; shape.parts = {}; }))));
      for (let i=0; i<fields.length; i+=2) form.append(row(...fields.slice(i,i+2)));
      return form;
    }
    case 'cross':
      return section(choice('Cross', 'variant', ['upright','saltire','burgundy','maltese','greek','latin']),
        row(fraction('Thickness %','thickness',.1,100), fraction('Border %','border',0,45)),
        fraction('Offset %','offset',0,100));
    case 'bands': {
      const weights = el('input',{value:shape.weights.join(' '), type:'text'});
      weights.onchange = () => {
        const values = weights.value.trim().split(/[ ,:]+/).map(Number);
        if (values.length <= 64 && values.every(n => Number.isInteger(n) && n >= 1 && n <= 65535)) {
          edit('weights')(values);
        } else {
          weights.value = shape.weights.join(' ');
          report('Enter 1 to 64 positive whole numbers up to 65535.');
        }
      };
      return section(choice('Direction','direction',['horizontal','vertical','diagonal','reverse']),
        label('Stripe weights',weights), hint('Use 1 2 1 for a double-width middle stripe. Colours repeat in order.'));
    }
    case 'check': {
      const checkbox = el('input',{type:'checkbox', checked:shape.diamond});
      checkbox.onchange = () => edit('diamond')(checkbox.checked);
      return section(row(number('Columns',shape.columns,1,32,edit('columns'),1),
        number('Rows',shape.rows,1,32,edit('rows'),1)),
        el('label',{className:'check-label'},checkbox,'Diamonds'));
    }
    case 'group':
      return section(choice('Clip shape','clip',['rectangle','circle','shield','diamond']),
        button('Add to group', () => library(state, true)));
    case 'vector':
      return section(choice('Fit','fit',{contain:'Fit in centre',hoist:'Fit at hoist',cover:'Fill and crop'}));
    default:
      return null;
  }
}

function inkControl(state, name, key, change) {
  const palette = state.design.palette;
  const color = paint(state.design, key);
  const opts = new Map(Object.keys(palette).map(k => [k, title(k)]));
  opts.set('', 'Custom');
  const link = select(Object.fromEntries(opts), Object.hasOwn(palette, key) ? key : '',
    choice => change(choice || color));
  link.setAttribute('aria-label',name + ' palette slot');
  return el('div', {className:'ink-row'}, swatch(color,name,change),link,hex(color,name,change));
}

function inks(state, item) {
  const {shape, paints} = item;
  if (shape.kind === 'group') return null;
  if (shape.kind === 'vector') {
    const colors = state.design.assets[shape.asset].colors;
    const rows = colors.map(c => inkControl(state, 'Map ' + c, shape.paint_map[c] ?? c,
      set(state, shape.paint_map, c)));
    if (!rows.length) return null;
    return section(...rows, button('Reset original colours', () => set(state, shape, 'paint_map')({})));
  }
  const count = {motif:4,cross:2,check:2}[shape.kind] || paints.length;
  const names = shape.kind === 'motif' ? ['Silhouette','Accent','Highlight','Details'] : [];
  const rows = Array.from({length:count}, (_,i) => {
    const name = names[i] ?? 'Paint ' + (i+1);
    return inkControl(state, name, paints[i % paints.length], value => state.change(() => {
      const before = [...paints];
      while (paints.length <= i) paints.push(before[paints.length % before.length]);
      paints[i] = value;
    }));
  });
  if (shape.kind === 'bands') {
    rows.push(el('div',{className:'tools'},
      action('Remove last colour','delete',()=>state.change(()=>paints.pop()),paints.length <= 1),
      button('Add colour',()=>state.change(()=>paints.push(paints[0])),'outline small')));
    rows.at(-1).lastChild.disabled = paints.length >= 64;
  }
  return section(...rows);
}

function placement(state, item) {
  const fraction = (name, key, min, max) =>
    number(name, item[key]*100, min, max, v => set(state,item,key)(v/100));
  const flip = button('Mirror', () => set(state,item,'mirror')(!item.mirror));
  flip.setAttribute('aria-pressed',String(item.mirror));
  return section(
    row(fraction('Centre X %','x',-100,200),fraction('Centre Y %','y',-100,200)),
    row(fraction('Width %','w',.1,400),fraction('Height %','h',.1,400)),
    row(number('Rotation °',item.rotation,-360,360,set(state,item,'rotation')), flip),
    hint('Drag directly on the flag. Hold Alt to bypass snapping.'));
}

export function properties(state) {
  const node = $('#properties');
  const entry = current(state);
  if (!entry) {
    node.replaceChildren(el('h2',{},'Inspector'),hint('Choose a layer to edit its appearance and position.'));
    return;
  }
  const {item, inherited} = entry;
  const headingBar = el('div',{className:'section-head'},el('h2',{},layerName(item)),
    action(item.locked ? 'Unlock' : 'Lock',item.locked ? 'lock' : 'unlock',
      () => set(state,item,'locked')(!item.locked),inherited));
  node.replaceChildren(headingBar);
  if (inherited || subtreeLocked(item)) {
    const locked = inherited ? 'Unlock the parent group to edit this layer.' :
      item.locked ? 'Unlock this layer to edit it.' : 'Unlock child layers to change the group.';
    node.append(section(hint(locked)));
    return;
  }
  const options = parameters(state,item);
  if (options) node.append(options);
  const colors = inks(state,item);
  if (colors) node.append(heading('Colours'),colors);
  node.append(heading('Placement'), placement(state,item));
}

// Convert between screen positions and nested, rotated layer coordinates.
function boxes(layers, width, height, parent = new DOMMatrix(), frozen = false) {
  const all = [];
  for (const item of layers) {
    if (!item.visible) continue;
    const w = width * item.w, h = height * item.h;
    const m = parent.translate(item.x*width, item.y*height)
      .rotate(item.rotation).scale(item.mirror ? -1 : 1, 1);
    all.push({item,w,h,m,parent,width,height,frozen:frozen || subtreeLocked(item)});
    if (item.shape.kind === 'group') {
      all.push(...boxes(item.shape.layers,w,h,m.translate(-w/2,-h/2),frozen || item.locked));
    }
  }
  return all;
}

function contains({item,m,w,h}, point) {
  const {x,y} = m.inverse().transformPoint(point);
  if (Math.abs(x) > w/2 || Math.abs(y) > h/2) return false;
  const size = Math.min(w,h);
  switch (item.shape.kind) {
    case 'motif': return Math.max(Math.abs(x),Math.abs(y)) <= size/2;
    case 'disc': return Math.hypot(x,y) <= size/2;
    case 'cross': {
      const {thickness, border, variant, offset} = item.shape;
      const r = size * (thickness/2 + border);
      if (variant === 'upright') return Math.abs(y)<=r || Math.abs(x-(offset-.5)*w)<=r;
      if (variant === 'saltire') return Math.abs(Math.abs(x)*h-Math.abs(y)*w) <= r*Math.hypot(w,h);
      return true;
    }
    default: return true;
  }
}

const anchors = [0,.25,1/3,.5,2/3,.75,1];
function snap(value, enabled, guide) {
  const anchor = enabled ? anchors.find(x => Math.abs(x-value)<.013) : undefined;
  guide.hidden = anchor === undefined;
  if (!guide.hidden) {
    if (guide.classList.contains('vertical')) {
      guide.style.left = 100 * ($('.back-face') ? 1-anchor : anchor) + '%';
    } else guide.style.top = 100 * anchor + '%';
  }
  return anchor ?? Math.min(2,Math.max(-1,Math.round(value*10000)/10000));
}

export function bindDrag(state) {
  const frame = $('#frame');
  const xGuide = $('.vertical'), yGuide = $('.horizontal');
  const point = event => {
    const box = frame.getBoundingClientRect();
    return new DOMPoint($('.back-face') ? box.right-event.clientX : event.clientX-box.left,
      event.clientY-box.top);
  };
  let drag;
  frame.onpointerdown = event => {
    if (event.button !== 0 || drag) return;
    const start = point(event);
    const stack = boxes(state.design.layers,frame.clientWidth,frame.clientHeight);
    const target = stack.reverse().find(entry => contains(entry,start));
    if (!target) return;
    state.select(target.item.id);
    if (target.frozen) return;
    const {item,parent} = target;
    drag = {target,start:parent.inverse().transformPoint(start), x:item.x,y:item.y};
    frame.setPointerCapture(event.pointerId);
    frame.classList.add('moving');
  };
  frame.onpointermove = event => {
    if (!drag || !frame.hasPointerCapture(event.pointerId)) return;
    const {target, start, x, y} = drag;
    const {parent, item, width, height} = target;
    const end = parent.inverse().transformPoint(point(event));
    if (!drag.moved && Math.hypot(end.x-start.x,end.y-start.y) < 3) return;
    if (!drag.moved) state.record();
    drag.moved = true;
    const enabled = !event.altKey && $('#snap').getAttribute('aria-pressed') === 'true';
    item.x = snap(x + (end.x-start.x)/width, enabled, xGuide);
    item.y = snap(y + (end.y-start.y)/height, enabled, yGuide);
    if (!parent.isIdentity) xGuide.hidden = yGuide.hidden = true;
    state.preview(true);
  };
  frame.onlostpointercapture = () => {
    frame.classList.remove('moving');
    xGuide.hidden = yGuide.hidden = true;
    if (drag?.moved) state.refresh();
    drag = null;
  };
}
