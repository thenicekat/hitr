const root = document.getElementById('note-editor');
const toolbar = document.getElementById('note-format-toolbar');
const popupHost = document.getElementById('note-reminder-popup');
let selectedLine = null;
let popupLine = null;
const expandedStacks = new Set();
const newId = () => `line-${Array.from(crypto.getRandomValues(new Uint8Array(16)), byte => byte.toString(16).padStart(2, '0')).join('')}`;
root.innerHTML = noteContent.clean(await dioxus.recv());
document.execCommand('styleWithCSS', false, false);

function lineAtCursor() {
  const node = window.getSelection()?.anchorNode;
  if (!node || !root.contains(node)) return null;
  const element = node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement;
  const task = element.closest('[data-task-id]');
  if (task && root.contains(task)) return task;
  const block = element.closest('div,p,h2,h3,li,blockquote,pre');
  return block && block !== root && root.contains(block) ? block : null;
}

function putCaret(line) {
  root.focus();
  const range = document.createRange();
  const text = [...line.childNodes].find(node => !node.hasAttribute?.('data-editor-ui'));
  if (text) range.setStartBefore(text); else range.selectNodeContents(line);
  range.collapse(true);
  const selection = window.getSelection();
  selection.removeAllRanges();
  selection.addRange(range);
  selectedLine = line;
}

function ensureLine() {
  let line = lineAtCursor() || (selectedLine?.isConnected ? selectedLine : null);
  if (!line) {
    root.focus();
    document.execCommand('formatBlock', false, 'div');
    line = lineAtCursor();
  }
  if (!line) {
    line = document.createElement('div');
    line.append(document.createElement('br'));
    root.append(line);
    putCaret(line);
  }
  return line;
}

function clearTask(line) {
  delete line.dataset.taskId;
  delete line.dataset.stackId;
  delete line.dataset.done;
  delete line.dataset.remindAt;
  line.classList.remove('action-line', 'reminder-due', 'reminder-revealed');
  line.querySelectorAll(':scope > [data-editor-ui]').forEach(element => element.remove());
}

function reminderLabel(line) {
  const time = Number(line.dataset.remindAt);
  if (!time) return 'Remind';
  if (time <= Date.now()) return 'Due';
  const date = new Date(time);
  return date.toLocaleString([], date.toDateString() === new Date().toDateString()
    ? { hour: 'numeric', minute: '2-digit' }
    : { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
}

function decorate() {
  for (const anchor of root.querySelectorAll('a[href]')) {
    anchor.title = `${anchor.getAttribute('href')} — ⌘-click to open in your browser`;
  }
  const seen = new Map();
  for (const line of root.querySelectorAll('[data-task-id]')) {
    // Enter can clone block attributes. Keep the reminder on the original
    // text and give a newly created task its own identity.
    const prior = seen.get(line.dataset.taskId);
    if (prior) {
      const replace = !noteContent.plain(prior.innerHTML).trim() && noteContent.plain(line.innerHTML).trim() ? prior : line;
      replace.dataset.taskId = newId();
      delete replace.dataset.remindAt;
      delete replace.dataset.done;
    }
    if (!noteContent.validId(line.dataset.taskId)) line.dataset.taskId = newId();
    seen.set(line.dataset.taskId, line);
    line.classList.add('action-line');
    const done = line.dataset.done === 'true';
    if (done) delete line.dataset.remindAt;
    line.classList.toggle('reminder-due', !done && Number(line.dataset.remindAt) > 0 && Number(line.dataset.remindAt) <= Date.now());
    let check = line.querySelector(':scope > .line-check');
    if (!check) {
      check = document.createElement('button');
      check.type = 'button';
      check.className = 'line-check';
      check.contentEditable = 'false';
      check.dataset.editorUi = '';
      check.dataset.action = 'check';
      check.setAttribute('role', 'checkbox');
      line.prepend(check);
    }
    check.setAttribute('aria-checked', String(done));
    check.setAttribute('aria-label', done ? 'Reopen this line' : 'Complete this line');
    check.textContent = done ? '✓' : '';
    let remind = line.querySelector(':scope > .line-remind');
    if (!remind) {
      remind = document.createElement('button');
      remind.type = 'button';
      remind.className = 'line-remind';
      remind.contentEditable = 'false';
      remind.dataset.editorUi = '';
      remind.dataset.action = 'remind';
      line.append(remind);
    }
    // Contenteditable keeps a trailing <br> as a caret placeholder. The
    // reminder belongs before it, beside the text, rather than on a new row.
    let trailingBreak = null;
    for (let node = line.lastChild; node; node = node.previousSibling) {
      if (node.hasAttribute?.('data-editor-ui') || (node.nodeType === Node.TEXT_NODE && !node.textContent.trim())) continue;
      if (node.nodeName !== 'BR') break;
      trailingBreak = node;
    }
    if (remind.nextSibling !== trailingBreak) line.insertBefore(remind, trailingBreak);
    const label = noteContent.plain(line.innerHTML);
    remind.hidden = done || (!line.dataset.remindAt && !label.trim());
    remind.textContent = reminderLabel(line);
    remind.setAttribute('aria-label', `Remind me about ${label.split('\n')[0] || 'this line'}`);
    remind.title = line.dataset.remindAt ? new Date(Number(line.dataset.remindAt)).toLocaleString() : 'Set a subtle reminder';
    line.querySelectorAll(':scope > .line-check').forEach(element => { if (element !== check) element.remove(); });
    line.querySelectorAll(':scope > .line-remind').forEach(element => { if (element !== remind) element.remove(); });
  }
  const stacks = new Map();
  for (const line of root.querySelectorAll('[data-task-id][data-stack-id]')) {
    if (!noteContent.validId(line.dataset.stackId)) { delete line.dataset.stackId; continue; }
    const lines = stacks.get(line.dataset.stackId) || [];
    lines.push(line);
    stacks.set(line.dataset.stackId, lines);
  }
  for (const [id, lines] of stacks) {
    const current = lines.find(line => line.dataset.done !== 'true');
    const anchor = current || lines[lines.length - 1];
    const expanded = expandedStacks.has(id);
    const currentIndex = current ? lines.indexOf(current) : lines.length;
    lines.forEach((line, index) => {
      line.classList.toggle('stack-upcoming', !expanded && index > currentIndex);
      line.querySelectorAll(':scope > .stack-toggle').forEach(button => button.remove());
    });
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'stack-toggle';
    button.contentEditable = 'false';
    button.dataset.editorUi = '';
    button.dataset.action = 'stack-toggle';
    button.textContent = expanded ? 'Hide upcoming' : `Stack · ${lines.length} steps`;
    button.setAttribute('aria-expanded', String(expanded));
    anchor.append(button);
  }
}

function notify() {
  decorate();
  dioxus.send(noteContent.inspect(root.innerHTML, true));
  onSelection();
}

function closePopup() {
  popupLine?.classList.remove('reminder-selection');
  popupHost.replaceChildren();
  popupLine = null;
}

function schedule(time) {
  if (!popupLine?.isConnected) { closePopup(); return; }
  if (time !== null && (!Number.isFinite(time) || time <= Date.now())) return;
  const line = popupLine;
  if (time === null) delete line.dataset.remindAt;
  else {
    if (!line.dataset.taskId) line.dataset.taskId = newId();
    line.dataset.remindAt = String(Math.round(time));
    delete line.dataset.done;
  }
  closePopup();
  notify();
  putCaret(line);
}

function openReminder(line) {
  closePopup();
  popupLine = line;
  line.classList.add('reminder-selection');
  const popup = document.createElement('section');
  popup.className = 'reminder-popover';
  popup.setAttribute('role', 'dialog');
  popup.setAttribute('aria-label', 'Remind me');
  const heading = document.createElement('strong');
  heading.textContent = 'Remind me';
  const description = document.createElement('p');
  description.textContent = 'The floating icon will glow softly when it’s time.';
  const choices = document.createElement('div');
  choices.className = 'reminder-choices';
  for (const [minutes, label] of [[5, 'In 5 min'], [15, 'In 15 min'], [30, 'In 30 min'], [60, 'In 1 hour']]) {
    const button = document.createElement('button');
    button.type = 'button';
    button.textContent = label;
    button.addEventListener('click', () => schedule(Date.now() + minutes * 60000));
    choices.append(button);
  }
  const custom = document.createElement('div');
  custom.className = 'reminder-custom';
  const input = document.createElement('input');
  input.type = 'datetime-local';
  input.setAttribute('aria-label', 'Reminder date and time');
  const set = document.createElement('button');
  set.type = 'button';
  set.textContent = 'Set';
  set.disabled = true;
  input.addEventListener('input', () => { set.disabled = !(new Date(input.value).getTime() > Date.now()); });
  set.addEventListener('click', () => schedule(new Date(input.value).getTime()));
  custom.append(input, set);
  const actions = document.createElement('div');
  actions.className = 'reminder-popover-actions';
  if (line.dataset.remindAt) {
    const clear = document.createElement('button');
    clear.type = 'button';
    clear.textContent = 'Clear reminder';
    clear.addEventListener('click', () => schedule(null));
    actions.append(clear);
  }
  const cancel = document.createElement('button');
  cancel.type = 'button';
  cancel.textContent = 'Cancel';
  cancel.addEventListener('click', () => { closePopup(); putCaret(line); });
  actions.append(cancel);
  popup.append(heading, description, choices, custom, actions);
  popupHost.replaceChildren(popup);
  choices.firstElementChild.focus();
}

function reveal() {
  const id = root.dataset.revealLine;
  if (!noteContent.validId(id)) return;
  const line = root.querySelector(`[data-task-id="${id}"]`);
  if (!line) { closePopup(); return; }
  root.querySelectorAll('.reminder-revealed').forEach(element => element.classList.remove('reminder-revealed'));
  line.classList.add('reminder-revealed');
  line.scrollIntoView({ block: 'center' });
  putCaret(line);
}

function insertLink(url, label) {
  const anchor = document.createElement('a');
  anchor.href = url;
  anchor.textContent = label;
  document.execCommand('insertHTML', false, anchor.outerHTML);
}

function openLinkEditor() {
  closePopup();
  const selection = window.getSelection();
  const range = selection?.rangeCount && root.contains(selection.getRangeAt(0).commonAncestorContainer)
    ? selection.getRangeAt(0).cloneRange() : document.createRange();
  if (!root.contains(range.commonAncestorContainer)) {
    range.selectNodeContents(root); range.collapse(false);
  }
  const node = range.startContainer;
  const existing = (node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement)?.closest('a');
  const anchor = existing && root.contains(existing) ? existing : null;
  if (anchor) range.selectNodeContents(anchor);
  const restore = () => { root.focus(); selection.removeAllRanges(); selection.addRange(range); };
  const popup = document.createElement('form');
  popup.className = 'reminder-popover link-popover';
  popup.setAttribute('role', 'dialog');
  popup.setAttribute('aria-label', anchor ? 'Edit link' : 'Add link');
  const heading = document.createElement('strong');
  heading.textContent = anchor ? 'Edit link' : 'Add link';
  const label = document.createElement('label');
  label.htmlFor = 'note-link-url'; label.textContent = 'Web address';
  const input = document.createElement('input');
  input.id = 'note-link-url'; input.type = 'url'; input.required = true;
  input.placeholder = 'https://example.com'; input.value = anchor?.getAttribute('href') || '';
  input.autocomplete = 'off'; input.spellcheck = false;
  const hint = document.createElement('p');
  hint.id = 'note-link-hint'; hint.textContent = 'Use an HTTP or HTTPS address. ⌘-click a link to open it in your browser.';
  input.setAttribute('aria-describedby', hint.id);
  const actions = document.createElement('div');
  actions.className = 'reminder-popover-actions';
  const cancel = document.createElement('button');
  cancel.type = 'button'; cancel.textContent = 'Cancel';
  cancel.addEventListener('click', () => { closePopup(); restore(); });
  if (anchor) {
    const remove = document.createElement('button');
    remove.type = 'button'; remove.textContent = 'Remove link';
    remove.addEventListener('click', () => {
      restore(); document.execCommand('unlink'); closePopup(); notify();
    });
    actions.append(remove);
  }
  const save = document.createElement('button');
  save.type = 'submit'; save.textContent = 'Save link';
  const validate = () => { save.disabled = !noteContent.webLink(input.value); };
  input.addEventListener('input', validate); validate();
  popup.addEventListener('submit', event => {
    event.preventDefault();
    const url = noteContent.webLink(input.value);
    if (!url || !root.isConnected) return;
    restore();
    if (range.collapsed) insertLink(url, input.value.trim());
    else document.execCommand('createLink', false, url);
    closePopup(); notify();
  });
  popup.addEventListener('keydown', event => {
    if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); closePopup(); restore(); }
    if (event.key === 'Tab') {
      const controls = [...popup.querySelectorAll('input,button:not(:disabled)')];
      const first = controls[0], last = controls.at(-1);
      if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus(); }
      else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus(); }
    }
  });
  actions.append(cancel, save); popup.append(heading, label, input, hint, actions);
  popupHost.replaceChildren(popup); input.focus(); input.select();
}

root.addEventListener('input', notify);
root.addEventListener('paste', event => {
  event.preventDefault();
  const text = event.clipboardData.getData('text/plain');
  const url = noteContent.webLink(text);
  if (url) {
    if (window.getSelection()?.isCollapsed) insertLink(url, text.trim());
    else document.execCommand('createLink', false, url);
  } else document.execCommand('insertText', false, text);
  notify();
});
root.addEventListener('drop', event => event.preventDefault());
root.addEventListener('click', event => {
  const anchor = event.target.closest('a');
  if (anchor && root.contains(anchor)) {
    event.preventDefault();
    const url = noteContent.webLink(anchor.getAttribute('href'));
    if (url && (event.metaKey || event.ctrlKey)) dioxus.send({ open_link: url });
    return;
  }
  const button = event.target.closest('[data-action]');
  const line = button?.closest('[data-task-id]');
  if (!line) { closePopup(); return; }
  event.preventDefault();
  if (button.dataset.action === 'check') {
    if (line.dataset.done === 'true') delete line.dataset.done;
    else { line.dataset.done = 'true'; delete line.dataset.remindAt; }
    closePopup();
    notify();
  } else if (button.dataset.action === 'stack-toggle') {
    const id = line.dataset.stackId;
    if (expandedStacks.has(id)) expandedStacks.delete(id); else expandedStacks.add(id);
    decorate();
  } else openReminder(line);
});

function createStack() {
  const insertionLine = ensureLine();
  closePopup();
  const popup = document.createElement('section');
  popup.className = 'reminder-popover';
  popup.setAttribute('role', 'dialog');
  popup.setAttribute('aria-label', 'Create task stack');
  const heading = document.createElement('strong');
  heading.textContent = 'Create task stack';
  const description = document.createElement('p');
  description.textContent = 'Enter one step per line. The next step appears when you complete the current one.';
  const input = document.createElement('textarea');
  input.className = 'stack-input';
  input.rows = 4;
  input.placeholder = 'First step\nNext step';
  input.setAttribute('aria-label', 'Steps, one per line');
  const actions = document.createElement('div');
  actions.className = 'reminder-popover-actions';
  const cancel = document.createElement('button');
  cancel.type = 'button'; cancel.textContent = 'Cancel';
  cancel.addEventListener('click', () => { closePopup(); putCaret(insertionLine); });
  const create = document.createElement('button');
  create.type = 'button'; create.textContent = 'Create stack'; create.disabled = true;
  input.addEventListener('input', () => { create.disabled = input.value.split('\n').filter(text => text.trim()).length < 2; });
  create.addEventListener('click', () => {
    if (!insertionLine.isConnected) { closePopup(); return; }
    const id = newId();
    let after = insertionLine;
    for (const text of input.value.split('\n').map(text => text.trim()).filter(Boolean)) {
      const line = document.createElement('div');
      line.dataset.taskId = newId(); line.dataset.stackId = id;
      line.textContent = text;
      after.after(line); after = line;
    }
    closePopup(); notify();
  });
  actions.append(cancel, create); popup.append(heading, description, input, actions);
  popupHost.replaceChildren(popup); input.focus();
}

function toggleTask() {
  const line = ensureLine();
  if (line.dataset.taskId) clearTask(line);
  else line.dataset.taskId = newId();
  closePopup();
  notify();
}

root.addEventListener('keydown', event => {
  if ((event.metaKey || event.ctrlKey) && !event.shiftKey && event.key.toLowerCase() === 'k') {
    event.preventDefault(); openLinkEditor(); return;
  }
  if ((event.metaKey || event.ctrlKey) && event.shiftKey && event.key.toLowerCase() === 'l') {
    event.preventDefault();
    toggleTask();
  }
  const line = lineAtCursor();
  // A browser-created sibling inherits stack attributes and becomes hidden.
  // Split explicitly after the collapsed stack so the new caret stays visible.
  const selection = window.getSelection();
  if (event.key === 'Enter' && !event.shiftKey && !event.isComposing &&
      line?.dataset.stackId && !expandedStacks.has(line.dataset.stackId) &&
      noteContent.plain(line.innerHTML).trim() && selection?.isCollapsed &&
      line.contains(selection.anchorNode)) {
    event.preventDefault();
    const range = selection.getRangeAt(0).cloneRange();
    range.setEnd(line, line.childNodes.length);
    const remainder = range.extractContents();
    remainder.querySelectorAll('[data-editor-ui]').forEach(element => element.remove());
    const next = document.createElement('div');
    next.dataset.taskId = newId();
    next.append(remainder);
    if (!next.hasChildNodes()) next.append(document.createElement('br'));
    const stackLines = [...root.querySelectorAll('[data-task-id][data-stack-id]')]
      .filter(item => item.dataset.stackId === line.dataset.stackId);
    stackLines[stackLines.length - 1].after(next);
    notify();
    putCaret(next);
    return;
  }
  if (event.key === 'Enter' && !event.shiftKey && !event.isComposing && line?.dataset.taskId && !noteContent.plain(line.innerHTML).trim()) {
    event.preventDefault();
    clearTask(line);
    notify();
  }
});

toolbar.addEventListener('mousedown', event => { if (event.target.closest('button')) event.preventDefault(); });
toolbar.addEventListener('click', event => {
  const button = event.target.closest('button');
  if (!button) return;
  if (button.dataset.action === 'link') { openLinkEditor(); return; }
  if (button.dataset.action === 'task') { toggleTask(); return; }
  if (button.dataset.action === 'stack') { createStack(); return; }
  if (button.dataset.action === 'remind') { openReminder(ensureLine()); return; }
  if (!button.dataset.command) return;
  const line = lineAtCursor();
  const task = line?.dataset.taskId ? {
    taskId: line.dataset.taskId,
    done: line.dataset.done,
    remindAt: line.dataset.remindAt,
    stackId: line.dataset.stackId,
  } : null;
  root.focus();
  const value = button.dataset.command === 'formatBlock' && button.getAttribute('aria-pressed') === 'true'
    ? 'p' : button.dataset.value;
  document.execCommand(button.dataset.command, false, value || null);
  // Formatting a paragraph as a heading/list may replace the block node.
  // Keep the actionable line's identity and deadline on that replacement.
  const replacement = lineAtCursor();
  if (task && replacement && (!line.isConnected || !line.dataset.taskId)) {
    for (const [key, value] of Object.entries(task)) {
      if (value !== undefined) replacement.dataset[key] = value;
    }
  }
  notify();
});

function onSelection() {
  if (!root.contains(window.getSelection()?.anchorNode)) return;
  const line = lineAtCursor();
  if (line) selectedLine = line;
  for (const button of toolbar.querySelectorAll('[data-command]')) {
    const command = button.dataset.command;
    const pressed = command === 'formatBlock'
      ? document.queryCommandValue(command) === button.dataset.value
      : document.queryCommandState(command);
    button.setAttribute('aria-pressed', String(pressed));
  }
  toolbar.querySelector('[data-action="task"]')?.setAttribute('aria-pressed', String(!!line?.dataset.taskId));
}

function onKey(event) {
  if (event.key === 'Escape' && popupLine) {
    const line = popupLine;
    closePopup();
    putCaret(line);
    return;
  }
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'f') {
    if (!root.getClientRects().length || popupHost.firstChild || document.querySelector('.preferences, .modal-bg')) return;
    event.preventDefault();
    const search = document.getElementById('note-search');
    if (search) {
      if (!search.getClientRects().length) document.querySelector('.window-tools .sidebar-toggle')?.click();
      requestAnimationFrame(() => { search.focus(); search.select(); });
    }
    else document.getElementById('browse-notes')?.click();
    return;
  }
  const target = event.target;
  if (event.isComposing || !target.matches?.('#note-search, .note-result')) return;
  const search = document.getElementById('note-search');
  const results = document.querySelector('.note-results');
  if (target === search && event.key === 'Enter') {
    event.preventDefault();
    results.firstElementChild?.click();
  } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
    event.preventDefault();
    if (target === search) {
      (event.key === 'ArrowDown' ? results.firstElementChild : results.lastElementChild)?.focus();
    } else if (event.key === 'ArrowUp') {
      (target.previousElementSibling || search).focus();
    } else {
      (target.nextElementSibling || search).focus();
    }
  }
}
document.addEventListener('selectionchange', onSelection);
document.addEventListener('keydown', onKey);
const revealObserver = new MutationObserver(reveal);
root.addEventListener('hitr-reveal-line', reveal);
revealObserver.observe(root, { attributes: true, attributeFilter: ['data-reveal-line'] });
const timer = setInterval(() => { if (root.isConnected) decorate(); }, 15000);
notify();
if (root.dataset.revealLine) reveal(); else root.focus();

// Dispose global listeners when Dioxus switches notes or collapses the window.
await new Promise(resolve => {
  const observer = new MutationObserver(() => {
    if (root.isConnected) return;
    clearInterval(timer);
    document.removeEventListener('selectionchange', onSelection);
    document.removeEventListener('keydown', onKey);
    revealObserver.disconnect();
    observer.disconnect();
    closePopup();
    resolve();
  });
  observer.observe(document.body, { childList: true, subtree: true });
});
