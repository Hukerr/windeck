async (action, scanRoot) => {
  const api = window.__TAURI_INTERNALS__;
  const call = (name, args) => api.invoke(name, args);
  const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
  const $ = selector => document.querySelector(selector);
  const report = value => call('quietshift_reply', { id: 2147483647, value });
  const key = (el, key, ctrlKey = false) => el.dispatchEvent(new KeyboardEvent('keydown', {key, ctrlKey, bubbles:true}));
  try {
    const choices = {off:0, minute:60, five:300, fifteen:900, thirty:1800, sixHours:21600};
    const interval = () => $('select[aria-label="检查间隔"]');
    if (Object.hasOwn(choices, action)) {
      const select = interval();
      if (!select || select.disabled) throw Error('missing interval');
      const option = [...select.options].find(o => Number(o.value) === choices[action]);
      if (!option || option.disabled) throw Error('choice not available');
      select.value = option.value;
      select.dispatchEvent(new Event('change',{bubbles:true}));
      for (let i=0; i<80; i++) {
        await wait(25);
        if (interval() && !interval().disabled && Number(interval().value) === choices[action]) break;
      }
    } else if (action === 'retry') {
      const button = [...document.querySelectorAll('button')].find(b=>b.innerText.trim()==='重试更新');
      if (!button || button.disabled) throw Error('missing retry');
      button.click();
    } else if (action === 'enable' || action === 'disable') {
      const toggle = $('button[aria-label="自动更新"]') ??
        [...document.querySelectorAll('button')].find(b => b.innerText.trim() === '启用自动更新');
      if (!toggle) throw Error('missing opt-in');
      if ((toggle.getAttribute('aria-checked') === 'true') !== (action === 'enable')) toggle.click();
    } else if (action === 'draft' || action === 'discard') {
      // Only touch the unsaved preset. Never apply a Windows power action.
      const names = action === 'draft' ? ['日常省心','办公专注'] : ['撤销修改'];
      const button = [...document.querySelectorAll('main button')].find(b =>
        names.includes(b.innerText.trim()) && (action === 'discard' || b.classList.contains('bg-surface')));
      if (!button) throw Error('missing power form');
      button.click();
    } else if (action === 'weather') {
      const layout = await call('get_dashboard_layout');
      if (!layout.widgets.length) {
        layout.widgets.push({id:'forecast',kind:'weather',size:'md',target:'',accent:'blue'});
        await call('save_dashboard_layout', {layout});
      }
      await call('open_weather_window', {drag:false});
      const {config} = await call('get_float_ball_status');
      config.enabled = true;
      await call('save_float_ball_config', {config});
    } else if (action === 'scan') {
      const token = api.transformCallback(() => {});
      const result = await call('analyze_disk_space', {root:scanRoot,onProgress:'__CHANNEL__:' + token});
      window.scanFinished = !!result;
    } else if (action === 'dialog') {
      window.modal = document.body.appendChild(document.createElement('dialog'));
      window.modal.showModal();
    } else if (action === 'cancel') window.modal?.close();
    else if (action === 'compose' || action === 'done') {
      document.dispatchEvent(new CompositionEvent(action==='compose'?'compositionstart':'compositionend',{bubbles:true}));
    } else if (['type','edit','find','typing'].includes(action)) {
      if (!$('[data-qs-search]')) {
        $('main').scrollTop = 165;
        key(window, 'k', true);
        await wait(100);
      }
      const el = $('[data-qs-search]');
      el.focus();
      const change = v => {
        el.value = v;
        el.dispatchEvent(new InputEvent('input', {bubbles:true,data:v}));
        el.setSelectionRange(1,4,'backward');
      };
      if (action === 'typing') {
        for (const c of 'Shift') {
          await wait(600);
          change(el.value+c);
        }
      } else change(action==='edit'?'磁盘空间分析':action==='type'?'Quiet':'QuietShift');
    } else if (action === 'enter') key($('[data-qs-search]'), 'Enter');
    await wait(150);
    const f = $('[data-qs-search]');
    await report({action, version:document.body.innerText.match(/v\d+\.\d+\.\d+/)?.[0],
      isSettings:!!$('button[aria-label="自动更新"]'), scan:!!window.scanFinished,
      interval:interval()?.value, choices:interval() && [...interval().options].map(o => Number(o.value)),
      sdkVisible:/\bSDK\b|sdkInterval|sdk-plan/i.test($('main')?.innerText ?? ''),
      sdkFields:Object.keys(await call('quietshift_status')).filter(k => /sdk/i.test(k)),
      dns:!!$('main')?.innerText.includes('DNS 延迟'),
      draft:!!$('main [data-qs-busy]'),
      loaded:$('main')?.dataset.ready, scroll:$('main')?.scrollTop,
      text:f?.value, selection:f && [f.selectionStart,f.selectionEnd,f.selectionDirection],
      focus:!!f && f===document.activeElement, match:$('[data-selected=true]')?.innerText.slice(0,64),
      legacy:!!$('[data-wd-release]'), visible:document.visibilityState});
  } catch (e) { await report({action,error:String(e?.message ?? e).slice(0,200)}); }
}