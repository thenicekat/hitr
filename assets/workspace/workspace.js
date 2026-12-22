// Installed once when Dioxus mounts the workspace.
(() => {
  const divider = document.getElementById('response-divider');
  if (divider) {
    const panel=divider.closest('.request-workspace');
    const editor=panel.querySelector('.req-editor');
    // Read the rendered layout so resizing follows the narrow-window fallback.
    const sideBySide=()=>getComputedStyle(divider).cursor==='col-resize';
    const available = () => {
      const style = getComputedStyle(panel);
      return {
        width: panel.clientWidth - parseFloat(style.paddingRight),
        height: panel.clientHeight - parseFloat(style.paddingTop) - parseFloat(style.paddingBottom),
      };
    };
    const resize=value=>{
      const size = available();
      if(sideBySide()) {
        const width=Math.max(420,Math.min(size.width-332,value));
        panel.style.setProperty('--request-share',`${width/size.width*100}%`);
      } else {
        panel.style.setProperty('--editor-height',`${Math.max(220,Math.min(size.height*.7,value))}px`);
      }
      updateSeparator();
    };
    const updateSeparator=()=>{
      const horizontal=sideBySide(), size=available();
      divider.setAttribute('aria-orientation',horizontal?'vertical':'horizontal');
      divider.setAttribute('aria-valuemin',horizontal?'420':'220');
      divider.setAttribute('aria-valuemax',String(Math.round(horizontal?size.width-332:size.height*.7)));
      divider.setAttribute('aria-valuenow',String(Math.round(horizontal?editor.offsetWidth:editor.offsetHeight)));
    };
    divider.addEventListener('pointerdown',event=>{
      if(event.button!==0)return;
      event.preventDefault();divider.setPointerCapture(event.pointerId);
    });
    divider.addEventListener('pointermove',event=>{
      if(!divider.hasPointerCapture(event.pointerId))return;
      const rect=panel.getBoundingClientRect();
      resize(sideBySide()?event.clientX-rect.left:event.clientY-rect.top-parseFloat(getComputedStyle(panel).paddingTop));
    });
    divider.addEventListener('pointerup',event=>{
      if(divider.hasPointerCapture(event.pointerId))divider.releasePointerCapture(event.pointerId);
    });
    divider.addEventListener('keydown',event=>{
      const horizontal=sideBySide();
      const decrease=horizontal?'ArrowLeft':'ArrowUp', increase=horizontal?'ArrowRight':'ArrowDown';
      if(event.key===decrease||event.key===increase){
        event.preventDefault();resize((horizontal?editor.offsetWidth:editor.offsetHeight)+(event.key===decrease?-24:24));
      }
    });
    // Keep accessibility attribute writes out of the WebKit layout pass.
    let pending = 0;
    const observer = new ResizeObserver(() => {
      if (!pending) pending = requestAnimationFrame(() => {
        pending = 0;
        updateSeparator();
      });
    });
    observer.observe(panel);observer.observe(editor);
    updateSeparator();
  }

  // Apply editing preferences on focus, including fields added by dialogs.
  document.addEventListener('focusin', ({ target }) => {
    if (!target.matches('input, textarea')) return;
    target.setAttribute('autocapitalize', 'off');
    target.setAttribute('autocorrect', 'off');
    target.spellcheck = false;
  });

  let lastActivity = 0;
  function touchVault() {
    const now = Date.now();
    if (now - lastActivity <= 30000) return;
    lastActivity = now;
    window.__TAURI__?.core.invoke('touch_vault');
  }
  document.addEventListener('keydown', touchVault);
  document.addEventListener('pointerdown', touchVault);

  // Only travel between adjacent selections. An item across the list should
  // appear in place instead of flashing a highlight over unrelated requests.
  document.addEventListener('click', e => {
    const next = e.target.closest('.request-row');
    if (!next) return;
    const previous = document.querySelector('.request-row.selected');
    const delta = previous ? previous.getBoundingClientRect().top - next.getBoundingClientRect().top : 0;
    next.style.setProperty('--from-row', Math.abs(delta) < 80 ? delta + 'px' : '0px');
  }, true);
  const popovers = '.collection-selector, .request-more, .history-menu';
  function dismiss(except, restoreFocus = false) {
    for (const owner of document.querySelectorAll(popovers)) {
      if (owner.contains(except)) continue;
      const trigger = owner.querySelector(':scope > [aria-expanded=true], :scope > summary');
      if (!trigger) continue;
      if (owner.matches('details')) {
        if (!owner.open) continue;
        owner.open = false;
      } else trigger.click();
      if (restoreFocus) trigger.focus();
    }
  }
  document.addEventListener('pointerdown', e => dismiss(e.target), true);
  document.addEventListener('focusin', e => dismiss(e.target));
  // Dioxus owns collection dismissal. Closing in capture can remove the
  // clicked button before WebKit dispatches its action. History is native.
  document.addEventListener('click', e => {
    const owner = e.target.closest('.history-popover button')?.closest('details');
    if (owner) owner.open = false;
  });
  // Reuse button actions so shortcuts respect disabled controls and cannot cancel a send.
  const shortcuts = {
    n: '#new-request',
    k: '#quick-actions',
    s: '#save-request',
    enter: '#send-request',
    f: '#find-response',
    '\\': '.window-tools .sidebar-toggle, .rail-drag:not([hidden]) .sidebar-toggle',
  };
  document.addEventListener('keydown', e => {
    if (e.key === 'Escape' && !document.querySelector('.modal-bg')) dismiss(null, true);
    if (e.metaKey || e.ctrlKey) {
      const key = e.key.toLowerCase();
      const selector = key === 'n' && document.querySelector('#workspace-notes:not([hidden]) .new-note')
        ? '#workspace-notes .new-note' : shortcuts[key];
      if (!selector || document.querySelector('.modal-bg')) return;
      if (key === 'k' && e.target.closest('#workspace-notes')) return;
      if (['s', 'enter', 'f'].includes(key) && document.querySelector('.request-workspace[hidden]')) return;
      const button = document.querySelector(selector);
      if (!button && key !== 'enter') return;
      e.preventDefault();
      const search = key === 'f' && document.querySelector('.json-search-input');
      if (search) {
        search.focus();
        search.select();
      } else {
        button?.click();
      }
      return;
    }
    const owner = e.target.closest(popovers);
    if (!owner || !['ArrowDown','ArrowUp'].includes(e.key)) return;
    e.preventDefault();
    const trigger = owner.querySelector(':scope > button, :scope > summary');
    if (trigger.getAttribute('aria-expanded') === 'false' || (owner.matches('details') && !owner.open)) trigger.click();
    requestAnimationFrame(() => {
      const items = [...owner.querySelectorAll(':scope > div button:not(:disabled)')];
      const index = items.indexOf(e.target);
      const next = e.key === 'ArrowDown' ? (index+1)%items.length : index <= 0 ? items.length-1 : index-1;
      items[next]?.focus();
    });
  });

  // Move only the small reflection, at most once per frame.
  const reduced = window.matchMedia?.('(prefers-reduced-motion: reduce), (prefers-reduced-transparency: reduce)');
  if (reduced) {
    let frame = 0, x, y;
    document.addEventListener('pointermove', event => {
      if (reduced.matches || event.buttons || event.pointerType === 'touch') return;
      x = event.clientX;
      y = event.clientY;
      if (frame) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        const reflection = document.querySelector('.reflection');
        if (reflection) reflection.style.transform = `translate3d(${x}px,${y}px,0)`;
      });
    }, {passive:true});
  }

  document.addEventListener('keydown',event=>{
    if (['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key) &&
        !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey &&
        event.target.matches(':is(.workspace-tabs, .req-tabs) > [role="tab"]')) {
      const tabs = [...event.target.parentElement.querySelectorAll('[role="tab"]')];
      const index = tabs.indexOf(event.target);
      const next = {
        ArrowLeft: (index + tabs.length - 1) % tabs.length,
        ArrowRight: (index + 1) % tabs.length,
        Home: 0,
        End: tabs.length - 1,
      }[event.key];
      event.preventDefault();
      tabs[next].focus();
      tabs[next].click();
      return;
    }
    if(!['ArrowDown','ArrowUp'].includes(event.key)||!event.target.matches('.request-row,.draft-row'))return;
    const rows=[...document.querySelectorAll('.request-row,.draft-row')];
    const next=rows[rows.indexOf(event.target)+(event.key==='ArrowDown'?1:-1)];
    if(next){event.preventDefault();next.focus();next.click();}
  });
})();
