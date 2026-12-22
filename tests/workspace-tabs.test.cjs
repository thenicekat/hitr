const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const { JSDOM } = require('jsdom');

test('request tabs wrap, activate on focus movement and preserve editor shortcuts', t => {
  const dom = new JSDOM('<div class="req-tabs"></div><textarea></textarea>', {
    runScripts: 'outside-only',
  });
  const { window } = dom;
  t.after(() => window.close());
  const { document } = window;
  window.eval(readFileSync(join(__dirname, '../assets/workspace/workspace.js'), 'utf8'));

  // Dioxus mounts the editor after the workspace script is loaded.
  const activations = [];
  const tabs = Array.from({ length: 4 }, (_, index) => {
    const tab = document.createElement('button');
    tab.setAttribute('role', 'tab');
    tab.addEventListener('click', () => activations.push(index));
    document.querySelector('.req-tabs').append(tab);
    return tab;
  });
  const press = (key, modifiers = {}) => document.activeElement.dispatchEvent(
    new window.KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...modifiers })
  );

  tabs[0].focus();
  for (const [key, index] of [['ArrowLeft', 3], ['ArrowRight', 0], ['End', 3], ['Home', 0]]) {
    assert.equal(press(key), false);
    assert.equal(document.activeElement, tabs[index]);
  }
  assert.equal(press('ArrowRight', { metaKey: true }), true);
  assert.equal(press('Tab'), true);
  document.querySelector('textarea').focus();
  assert.equal(press('Home'), true);
  assert.deepEqual(activations, [3, 0, 3, 0]);
});

test('workspace tabs activate independently of the request editor tabs', t => {
  const dom = new JSDOM(`
    <div class="workspace-tabs" role="tablist">
      <button role="tab">Requests</button>
      <button role="tab">Agent Access &amp; Environments</button>
      <button role="tab">Plugins</button>
      <button role="tab">Notes</button>
    </div>
    <div class="req-tabs" role="tablist"><button role="tab">Body</button></div>
  `, { runScripts: 'outside-only' });
  const { window } = dom;
  t.after(() => window.close());
  const { document } = window;
  window.eval(readFileSync(join(__dirname, '../assets/workspace/workspace.js'), 'utf8'));

  const activations = [];
  document.addEventListener('click', event => activations.push(event.target.textContent));
  document.querySelector('.workspace-tabs button').focus();
  for (const key of ['ArrowRight', 'ArrowRight', 'End', 'ArrowRight']) {
    document.activeElement.dispatchEvent(new window.KeyboardEvent('keydown', { key, bubbles: true }));
  }
  assert.deepEqual(activations, ['Agent Access & Environments', 'Plugins', 'Notes', 'Requests']);
});

test('request shortcuts follow the active tab and never click Cancel', t => {
  const dom = new JSDOM(`
    <div class="request-workspace">
      <button id="save-request"></button><button id="send-request"></button>
    </div>
    <button id="quick-actions"></button><button id="new-request"></button>
    <div id="workspace-notes" hidden><button class="new-note" id="new-note"></button></div>
  `, { runScripts: 'outside-only' });
  const { window } = dom;
  t.after(() => window.close());
  const { document } = window;
  const clicks = [];
  const press = (key, target = document.body) => target.dispatchEvent(
    new window.KeyboardEvent('keydown', { key, metaKey: true, bubbles: true, cancelable: true })
  );
  document.addEventListener('click', e => clicks.push(e.target.id));
  window.eval(readFileSync(join(__dirname, '../assets/workspace/workspace.js'), 'utf8'));

  assert.equal(press('Enter'), false);
  assert.equal(press('S'), false);
  document.querySelector('#send-request').id = 'cancel-request';
  press('Enter');
  press('n');
  document.querySelector('.request-workspace').hidden = true;
  document.querySelector('#workspace-notes').hidden = false;
  press('n');
  assert.equal(press('s'), true);
  assert.equal(press('k', document.querySelector('#workspace-notes')), true);
  document.body.appendChild(document.createElement('div')).className = 'modal-bg';
  assert.equal(press('k'), true);
  assert.deepEqual(clicks, ['send-request', 'save-request', 'new-request', 'new-note']);
});
