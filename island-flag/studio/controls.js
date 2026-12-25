// DOM helpers keep design names, imported colours and server diagnostics as text.
export const $ = selector => document.querySelector(selector);
export const title = key => key.replace(/[-_]/g, ' ').replace(/(^| )\w/g, c => c.toUpperCase());

export function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  Object.assign(node, props);
  node.append(...children.filter(child => child != null));
  return node;
}

const paths = {
  add: 'M12 5v14M5 12h14',
  plus: 'M12 5v14M5 12h14',
  close: 'M6 6l12 12M6 18L18 6',
  undo: 'M9 4L3 10l6 6M4 10h11a6 6 0 0 1 6 6v3',
  redo: 'M15 4l6 6-6 6M20 10H9a6 6 0 0 0-6 6v3',
  file: 'M5 2h9l5 5v15H5ZM14 2v6h5M12 11v7M8.5 14.5h7',
  folder: 'M3 19V5h7l2 3h9v3M3 19l3-8h16l-3 8Z',
  save: 'M4 3h12l5 5v13H3V3ZM7 3v6h9V3M7 21v-8h10v8',
  upload: 'M12 16V3M6 9l6-6 6 6M3 15v6h18v-6',
  download: 'M12 3v13M6 10l6 6 6-6M3 15v6h18v-6',
  edit: 'M4 16L16 4l4 4L8 20l-5 1ZM13 7l4 4',
  flip: 'M12 2v20M8 5l-6 14h6ZM16 5l6 14h-6Z',
  snap: 'M3 10V4h6M15 4h6v6M21 14v6h-6M9 20H3v-6M9 12h6M12 9v6',
  contrast: 'M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18Zm0 0v18M15 4v16M18 6v12',
  dice: 'M6 3h12q3 0 3 3v12q0 3-3 3H6q-3 0-3-3V6q0-3 3-3ZM7.5 7.5h.1M16.5 7.5h.1M12 12h.1M7.5 16.5h.1M16.5 16.5h.1',
  refresh: 'M3 11a9 9 0 0 1 16-5l2 3M21 3v6h-6M21 13a9 9 0 0 1-16 5l-2-3M3 21v-6h6',
  shuffle: 'M3 5h3c5 0 7 14 12 14h3M17 15l4 4-4 4M3 19h3c1.7 0 3-1.4 4.3-3M14 8c1-2 2.4-3 4-3h3M17 1l4 4-4 4',
  eye: 'M2 12Q12-3 22 12Q12 27 2 12ZM9 12a3 3 0 1 0 6 0a3 3 0 1 0-6 0Z',
  hidden: 'M3 3l18 18M6 7Q4 8 2 12q6 10 14 6M10 5q7-1 12 7l-3 4M9 10a3 3 0 0 0 5 5',
  lock: 'M5 10h14v11H5ZM8 10V7a4 4 0 0 1 8 0v3M12 14v3',
  unlock: 'M5 10h14v11H5ZM8 10V7a4 4 0 0 1 8 0M12 14v3',
  up: 'M5 10l7-7 7 7M12 3v18',
  down: 'M5 14l7 7 7-7M12 21V3',
  duplicate: 'M9 9h12v12H9ZM15 6V3H3v12h3',
  delete: 'M3 6h18M6 6l1 15h10l1-15M9 6V3h6v3M10 10l.5 7M14 10l-.5 7',
  group: 'M3 3h7v7H3ZM14 14h7v7h-7ZM14 4h6v6M10 20H4v-6',
  field: 'M2 5h20v14H2Z',
  cross: 'M9 2h6v7h7v6h-7v7H9v-7H2V9h7Z',
  bands: 'M2 5h20v14H2ZM2 10h20M2 14h20',
  disc: 'M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18Z',
  check: 'M3 3h18v18H3ZM3 12h18M12 3v18M4 4l7 7M13 13l7 7',
  motif: 'M12 2l3 6 7 1-5 5 1 7-6-3-6 3 1-7-5-5 7-1Z',
  vector: 'M4 17Q4 4 17 4M15 2h5v5h-5ZM2 15h5v5H2ZM11 20l9-9',
};

export function icon(name) {
  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  const path = document.createElementNS(ns, 'path');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('class', 'icon');
  svg.setAttribute('aria-hidden', 'true');
  path.setAttribute('d', paths[name]);
  svg.append(path);
  return svg;
}

export function action(label, name, onclick, disabled = false) {
  const button = el('button', { type: 'button', title: label, disabled, onclick }, icon(name));
  button.setAttribute('aria-label', label);
  return button;
}

export const row = (...items) => el('div', {className: 'row'}, ...items);
export const section = (...items) => el('div', {className: 'controls'}, ...items);
export const heading = text => el('h3', {}, text);
export const label = (text, input) => el('label', {}, text, input);
export const hint = text => el('p', {className: 'hint'}, text);
export const button = (text, onclick, className = 'outline') =>
  el('button', {type: 'button', className, onclick}, text);

export function select(choices, current, change) {
  const items = Array.isArray(choices) ? choices.map(key => [key, title(key)]) : Object.entries(choices);
  const input = el('select', {}, ...items.map(([key, name]) => new Option(name, key)));
  input.value = current;
  input.onchange = () => change(input.value);
  return input;
}

export function number(name, value, min, max, change, step = 'any') {
  const input = el('input', {type: 'number', min, max, step, value: +value.toFixed(5)});
  input.onchange = () => {
    if (!Number.isFinite(input.valueAsNumber) || !input.validity.valid) {
      report('Choose a value from ' + min + ' to ' + max + '.');
      input.value = value;
    } else change(input.valueAsNumber);
  };
  return label(name, input);
}

export function swatch(value, name, change) {
  const input = el('input', { type: 'color', value: value.slice(0, 7), title: name });
  input.setAttribute('aria-label', name);
  const control = el('label', {className: 'swatch'}, input);
  control.style.setProperty('--paint', input.value);
  input.oninput = () => control.style.setProperty('--paint', input.value);
  input.onchange = () => change(input.value.toUpperCase());
  return control;
}

export function hex(value, name, change) {
  const input = el('input', {className: 'hex', type: 'text', value, maxLength: 7, spellcheck: false});
  input.setAttribute('aria-label', name + ' hex');
  input.onchange = () => {
    const code = input.value.trim().replace(/^#/, '');
    if (/^[a-f0-9]{6}$/i.test(code)) change('#' + code.toUpperCase());
    else {
      report('Use a six-digit hex colour such as #17354A.');
      input.value = value;
    }
  };
  return input;
}

let toastTimer;
export function report(message) {
  const node = $('#modal').open ? $('#modal-error') : $('#toast');
  node.textContent = message instanceof Error ? message.message : String(message);
  node.hidden = false;
  if (node.id === 'toast') {
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { node.hidden = true; }, 5000);
  }
}

export function dialog(name, wide = false) {
  const modal = $('#modal');
  $('#modal-title').textContent = name;
  $('#modal-error').hidden = true;
  const content = $('#modal-content');
  content.replaceChildren();
  modal.classList.toggle('wide', wide);
  modal.showModal();
  return content;
}

export async function api(op, args = {}, signal) {
  const response = await fetch('api', {
    method: 'POST', headers: {'Content-Type':'application/json'},
    body: JSON.stringify({op, ...args}), signal
  });
  if (!response.ok) {
    const info = await response.json().catch(() => null);
    throw new Error(info?.error || 'The studio could not process that design.');
  }
  return ['png','svg'].includes(op) ? response.blob() : response.json();
}

// Every view owns its URL until it is refreshed or detached.
const images = new WeakMap();
export function setImage(image, blob) {
  if (images.has(image)) URL.revokeObjectURL(images.get(image));
  const url = URL.createObjectURL(blob);
  images.set(image, url);
  image.src = url;
}
export function clearImages(node) {
  for (const image of node.querySelectorAll('img')) {
    if (images.has(image)) URL.revokeObjectURL(images.get(image));
    images.delete(image);
  }
}

export function save(blob, file) {
  const href = URL.createObjectURL(blob);
  const anchor = el('a', {href, download: file});
  anchor.click();
  setTimeout(() => URL.revokeObjectURL(href), 60000);
}
