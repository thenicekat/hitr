const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const { JSDOM } = require('jsdom');

const script = file => readFileSync(join(__dirname, '../assets/',file), 'utf8');
function view(t, body = '') {
  const dom = new JSDOM(body,{runScripts:'outside-only',url:'http://localhost/'});
  t.after(() => dom.window.close());
  return dom.window;
}
const tick = () => new Promise(resolve => setImmediate(resolve));

test('system follows live changes and explicit appearance takes precedence', async t => {
  const w = view(t);
  const media = new w.EventTarget();
  media.matches = false;
  w.matchMedia = () => media;
  let sync;
  w.__TAURI__ = {
    core: {invoke:async()=>({dark:false,follow_system:true})},
    event: {listen:async(_,fn)=>{sync=fn;}},
  };
  w.dioxus = {send(){}};
  w.eval('(async()=>{'+script('shared/theme.js')+'})()');
  await tick();
  const root=w.document.documentElement;
  assert.equal(root.dataset.theme,'light');
  assert.equal(root.dataset.tint,'Linen');
  sync({payload:{follow_system:true,tint:'Sky'}});
  await tick();
  media.matches=true;
  media.dispatchEvent(new w.Event('change'));
  assert.equal(root.dataset.theme,'dark');
  assert.equal(root.dataset.tint,'Sky');
  sync({payload:{dark:false,follow_system:false,tint:'Rose'}});
  await tick();
  media.dispatchEvent(new w.Event('change'));
  assert.equal(root.dataset.theme,'light');
  assert.equal(root.dataset.tint,'Rose');
  sync({payload:{dark:true}});
  await tick();
  assert.equal(root.dataset.theme,'dark');
});

test('keyboard shortcut reopens a collapsed sidebar and focuses JSON search', t => {
  const w=view(t,'<aside class="requests" hidden><button class="sidebar-toggle"></button></aside><header class="window-tools"><button class="sidebar-toggle"></button></header><div class="request-workspace"><button id="find-response"></button></div>');
  const clicks=[];
  w.document.addEventListener('click',e=>clicks.push(e.target.id||e.target.parentElement.className));
  w.eval(script('workspace/workspace.js'));
  for(const key of ['\\','f']) w.document.body.dispatchEvent(new w.KeyboardEvent('keydown',{key,bubbles:true,metaKey:true}));
  w.document.querySelector('.request-workspace').hidden = true;
  w.document.body.dispatchEvent(new w.KeyboardEvent('keydown',{key:'f',bubbles:true,metaKey:true}));
  assert.deepEqual(clicks,['window-tools','find-response']);
});

test('Escape closes only the front dialog and restores focus', async t => {
  const w=view(t,'<button id="open">Open</button>');
  const d=w.document;
  d.querySelector('#open').focus();
  w.eval(script('shared/dialogs.js'));
  for(const label of ['Import','Unlock']) {
    const bg=d.createElement('div');
    bg.className='modal-bg';
    bg.innerHTML='<section class="modal"><h3>'+label+'</h3><input autofocus><button>Cancel</button></section>';
    bg.querySelector('button').onclick=()=>bg.remove();
    d.body.append(bg);
    await tick();
  }
  for(const count of [1,0]) {
    d.activeElement.dispatchEvent(new w.KeyboardEvent('keydown',{key:'Escape',bubbles:true}));
    await tick();
    assert.equal(d.querySelectorAll('.modal').length,count);
  }
  assert.equal(d.activeElement.id,'open');
});

test('collection actions reach the app before the menu closes', t => {
  const w = view(t, `
    <div class="collection-selector">
      <button aria-expanded="true">Collection</button>
      <div class="collection-popover"><button>Show in Finder</button></div>
    </div>`);
  const d = w.document;
  const trigger = d.querySelector('[aria-expanded]');
  const menu = d.querySelector('.collection-popover');
  const action = menu.querySelector('button');
  const events = [];
  // WebKit can flush microtasks after a capture listener, before bubbling.
  w.queueMicrotask = callback => callback();
  trigger.onclick = () => { events.push('dismiss'); menu.remove(); };
  d.addEventListener('click', e => {
    if (e.target === action && action.isConnected) events.push('action');
  });
  w.eval(script('workspace/workspace.js'));
  action.click();
  assert.deepEqual(events, ['action']);
  action.dispatchEvent(new w.KeyboardEvent('keydown', {key:'Escape', bubbles:true}));
  assert.deepEqual(events, ['action', 'dismiss']);
  assert.equal(d.activeElement, trigger);
});
