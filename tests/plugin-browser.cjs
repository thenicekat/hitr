// Run after dx build --platform web. Only the ephemeral fixture origin is reachable.
const http = require('node:http');
const fs = require('node:fs');
const { chromium } = require('playwright');
const assert = require('node:assert/strict');
const path = require('node:path');
const build = process.env.CATALOG_RELEASE ? 'release' : 'debug';
const root = path.resolve(
  __dirname,
  '../target/dx/hitr-ui',
  build,
  'web/public',
);

const providers = [
  'github',
  'grafana',
  'vercel',
  'netlify',
  'slack',
  'notion',
  'granola',
  'fireflies',
  'todoist',
  'dropbox',
  'canva',
  'stripe',
  'klaviyo',
  'wix',
  'webflow',
  'linear',
  'atlassian',
  'monday',
  'airtable',
  'clickup',
  'amplitude',
  'posthog',
  'semrush',
  'gmail',
  'googlecalendar',
  'googledrive',
  'outlookcalendar',
  'outlookemail',
];

// Stream uncompressed debug WASM directly. Passing it through route.fulfill
// can exceed the browser's protocol message limit after base64 encoding.
function fixtureServer() {
  const types = {
    '.html': 'text/html', '.js': 'text/javascript',
    '.css': 'text/css', '.wasm': 'application/wasm',
  };
  return http.createServer((req, res) => {
    const pathname = new URL(req.url, 'http://127.0.0.1').pathname;
    const file = path.resolve(root, '.' + (pathname === '/' ? '/index.html' : pathname));
    const type = types[path.extname(file)];
    if (req.method !== 'GET' || !file.startsWith(root + path.sep) || !type) {
      res.writeHead(404).end();
      return;
    }
    res.setHeader('Content-Type', type);
    fs.createReadStream(file).on('error', () => res.writeHead(404).end()).pipe(res);
  });
}

async function run() {
  const browser = await chromium.launch({
    channel: 'chromium',
    headless: true,
  });
  const server = fixtureServer();
  try {
    await new Promise((resolve, reject) => {
      server.once('error', reject);
      server.listen(0, '127.0.0.1', resolve);
    });
    const origin = 'http://127.0.0.1:' + server.address().port;
    const page = await browser.newPage({
      viewport: { width: 1440, height: 800 },
      colorScheme: build === 'release' ? 'dark' : 'light',
      serviceWorkers: 'block',
    });
    page.setDefaultTimeout(4500);
    const errors = [];
    page.on('pageerror', (e) => errors.push(e.message));
    await page.route('**/*', (route) =>
      new URL(route.request().url()).origin === origin ? route.continue() : route.abort()
    );
    await page.addInitScript((providers) => {
      const plugins = providers.map((provider) => ({
        provider,
        connected: false,
        installed: false,
        account: null,
        enabled: 0,
        total: 0,
        revision: 1,
        browser: true,
        configured: false,
        write_scope: true,
        cli: provider === 'github',
      }));
      window.pluginFixtures = plugins;
      window.agentSettings = { selected: null, codex_model: '', claude_model: '' };
      window.agentStatus = { codex: 'signed_in', claude: 'signed_out' };
      window.agentTests = 0;
      window.githubLogins = [];
      window.agentModels = {
        codex: [{ id: 'gpt-fixture', name: 'GPT Fixture' }],
        claude: [{ id: 'opus[1m]', name: 'Opus' }],
      };
      window.__TAURI__ = {
        event: { listen: async () => () => {} },
        core: {
          invoke: async (cmd, a = {}) => {
            const p = plugins.find((x) => x.provider === a?.provider);
            switch (cmd) {
              case 'load':
                return {
                  root: '/fixture',
                  default_root: '/fixture',
                  requests: [],
                  envs: [],
                  warnings: [],
                };
              case 'load_notes_preferences':
                return { dark: false, follow_system: true, tint: 'Graphite', text_size: 15, always_on_top: true };
              case 'load_notes':
                return { active_id: '1', notes: [{ id: '1', title: 'Draft', html: '<p>Draft</p>' }] };
              case 'cancel_suggestions':
                window.stopScan('Suggestion scan cancelled.');
                break;
              case 'suggest_notes':
                if (window.pauseScan) {
                  return new Promise((_, reject) => { window.stopScan = reject; });
                }
                window.suggestionRequest = a.request;
                return [
                  {title: 'Send an update', reason: 'You offered to follow up.', source: 'slack', url: 'https://team.slack.com/archives/C123/p100'},
                  {title: 'Review changes', reason: 'Your review was requested.', source: 'linear', url: null},
                  {title: 'Confirm deadline', reason: 'Your team needs a date.', source: 'slack', url: null},
                ];
              case 'accept_suggestion':
                window.accepted = a.suggestion;
                if (window.rejectSave) throw 'Fixture save failed';
                return { active_id: '2', notes: [
                  { id: '1', title: 'Draft', html: '<p>Draft</p>' },
                  { id: '2', title: a.suggestion.title, html: '<div data-task-id="suggested-2">Review docs</div>' },
                ] };
              case 'open_note_link':
                window.openedSource = a.url;
                break;
              case 'vault_status':
                return { exists: true, unlocked: true };
              case 'agent_settings':
                return window.agentSettings;
              case 'github_accounts':
                if (window.githubLogins === null) throw 'Couldn’t verify your GitHub CLI account.';
                if (window.githubLogins === 'pending') return new Promise(resolve => { window.finishGithub = resolve; });
                return window.githubLogins;
              case 'agent_models':
                if (!window.agentModels[a.agent]) throw 'Catalog unavailable';
                return window.agentModels[a.agent];
              case 'agent_status':
                return window.agentStatus[a.agent];
              case 'save_agent_settings':
                window.agentSettings = a.settings;
                break;
              case 'test_agent':
                window.agentTests++;
                break;
              case 'mcp_help':
                return {
                  plugins: window.suggestionMode ? plugins.map(p => ({
                    ...p, revision: 9, connected: ['slack','github','linear','grafana'].includes(p.provider),
                    enabled_reads: p.provider === 'grafana' ? 0 : 2,
                  })) : plugins,
                  status: { state: 'ready' },
                  enabled: true,
                  client_config: '{"mcpServers":{}}',
                  codex_config: '[mcp_servers.hitr]',
                };
              case 'mcp_activity':
                return [];
              case 'connect_plugin':
                if (a.method === 'browser') {
                  const named = /^(google|outlook|gmail|slack)/.test(
                    a.provider,
                  );
                  if (a.options?.register === named || a.options.write)
                    throw 'Unexpected consent';
                  if (named && !a.options.client_id) throw 'Missing client ID';
                  if (a.options.editors !== (a.provider === 'googledrive'))
                    throw 'Editors mismatch';
                }
                if (
                  a.provider === 'slack' &&
                  a.method === 'browser' &&
                  (a.options?.client_id !== '1.2' || a.options.write)
                )
                  throw 'Consent mismatch';
                if (a.token === 'bad') throw 'Fixture authorization failed';
                Object.assign(p, {
                  connected: true,
                  installed: true,
                  total: 2,
                  account: 'demo',
                });
                break;
              case 'plugin_tools':
                return ['read', 'full'].map((kind) => ({
                  kind,
                  enabled: kind === 'read' && !!p.enabled,
                  name: p.provider + '_' + kind,
                  description: 'Fixture tool',
                }));
              case 'set_plugin_tool':
                p.enabled = Number(a.enabled);
                p.revision++;
                break;
              case 'refresh_plugin':
                p.revision++;
                break;
              case 'disconnect_plugin':
                Object.assign(p, {
                  connected: false,
                  installed: !a.remove,
                  enabled: 0,
                  total: 0,
                  account: null,
                });
                break;
              default:
                return {};
            }
          },
        },
      };
    }, providers);
    await page.goto(origin);
    try {
      const pluginsTab = page.getByRole('tab', { name: 'Plugins', exact: true });
      const footer = page.locator('.plugin-session');
      const checkSetupFooter = async () => {
        await footer.getByText(/Tools are off by default/).waitFor();
        assert.match(await footer.innerText(), /HITR encrypts credentials and permissions in your vault/);
        assert.equal(await page.locator('.signin-options').getByText(/Tools start off|Tools are off by default/).count(), 0);
      };
      const checkConnectedFooter = async () => {
        await footer.getByText(/Disconnect to remove saved credentials and permissions/).waitFor();
        assert.equal(await footer.locator('p').count(), 1);
        assert.equal(await page.locator('.tool-hint').count(), 1);
      };
      await pluginsTab.click();
      assert.equal(await pluginsTab.getAttribute('aria-selected'), 'true');
      assert.equal(await page.locator('#workspace-requests').isVisible(), false);
      await page.locator('.catalog-header').waitFor();
      assert.equal(await page.locator('.plugin-back').count(), 0);
      await page.getByRole('tab', { name: 'Requests', exact: true }).click();
      await page.locator('#workspace-requests:visible').waitFor();
      await pluginsTab.click();
      await page.locator('[data-plugin=github]').waitFor();
      const items = page.locator('.catalog-item');
      assert.deepEqual(
        await items.evaluateAll((rows) => rows.map((r) => r.dataset.plugin)),
        providers,
      );
      const [left, right] = await Promise.all([
        items.first().boundingBox(),
        items.nth(1).boundingBox(),
      ]);
      assert.equal(left.y, right.y);
      await page
        .locator(
          'html[data-theme=' + (build === 'release' ? 'dark' : 'light') + ']',
        )
        .waitFor();
      const tabs = page.locator('.window-tools .workspace-tabs [role=tab]');
      assert.deepEqual(
        await tabs.evaluateAll((nodes) => nodes.map((tab) => tab.getAttribute('aria-controls'))),
        ['workspace-requests', 'workspace-agent-access', 'workspace-plugins', 'workspace-notes'],
      );
      const frame = await page.locator('.app').evaluate(
        (app) => getComputedStyle(app, '::before').backgroundImage,
      );
      assert.match(frame, /^linear-gradient\(153deg, .* 58%, /);
      if (process.env.CATALOG_CAPTURE)
        await page.screenshot({ path: process.env.CATALOG_CAPTURE });
      const search = page.getByPlaceholder('Search plugins');
      await search.fill('grafana');
      await page.locator('.catalog-item').first().waitFor();
      await page.waitForFunction(
        () => document.querySelectorAll('.catalog-item').length === 1,
      );
      assert.equal(await items.first().getAttribute('data-plugin'), 'grafana');
      await search.fill('no-plugins-here');
      await page.getByText('No matching plugins').waitFor();
      await page.getByText('Browse plugins', { exact: true }).click();
      const filter = page.getByLabel('Filter by category');
      await filter.selectOption('Coming soon');
      await page.waitForFunction(
        () => document.querySelectorAll('.catalog-item').length === 5,
      );
      assert.equal(await page.locator('.catalog-item:disabled').count(), 5);
      await filter.selectOption('');
      await page.getByTitle('Refresh plugins').click();
      await page.evaluate(() => Object.assign(window.pluginFixtures.find(p => p.provider === 'grafana'), {
        installed: true, saved: true, reauthenticate: true, issue: 'Sign in again.'
      }));
      await page.getByTitle('Refresh plugins').click();
      await page.locator('[data-plugin=grafana]').getByText('Sign in again').click();
      await page.getByText('Sign in again.', {exact:true}).waitFor();
      assert.doesNotMatch(await footer.innerText(), /Tools are off by default/);
      assert.match(await footer.innerText(), /All local agents/);
      assert.equal(await page.getByText('Retry connection').count(), 0);
      assert.equal(await page.locator('.plugin-tool').count(), 0);
      await page.evaluate(() => Object.assign(window.pluginFixtures.find(p => p.provider === 'grafana'), {
        installed: false, saved: false, reauthenticate: false, issue: null
      }));
      await page.locator('.plugin-back').click();
      await page.locator('[data-plugin=github]').click();
      await page.getByText('Continue in browser').waitFor();
      await checkSetupFooter();
      await page.getByText('Use GitHub CLI', { exact: true }).click();
      await page.getByText('gh auth login --hostname github.com').waitFor();
      assert.equal(await page.locator('.account-choice').count(), 0);
      await page.evaluate(() => { window.githubLogins = null; });
      await page.getByRole('button', { name: 'Check again' }).click();
      await page.getByText('gh auth status --hostname github.com').waitFor();
      await page.locator('.signin-method [role=alert]').waitFor();
      await page.evaluate(() => { window.githubLogins = 'pending'; });
      await page.getByRole('button', { name: 'Check again' }).click();
      await page.getByText('Checking GitHub CLI…').waitFor();
      assert.equal(await page.locator('.signin-method [role=alert]').count(), 0);
      await page.evaluate(() => window.finishGithub(['alice', 'bob']));
      await page.getByText('Continue as @alice').waitFor();
      await page.getByText('Continue as @bob').waitFor();
      await page.getByText('Change method').click();
      await page
        .getByText('Use a personal access token', { exact: true })
        .click();
      await page.locator('#github-token').fill('demo');
      await page.getByText('Connect GitHub', { exact: true }).click();
      await page.getByTitle('Refresh GitHub tools').waitFor();
      await checkConnectedFooter();
      await page.locator('.plugin-back').click();
      await page
        .locator('.catalog-tabs button')
        .filter({ hasText: 'Manage' })
        .click();
      await page.waitForFunction(
        () => document.querySelectorAll('.catalog-item').length === 1,
      );
      await page.getByTitle('Show available plugins').click();
      await page.locator('[data-plugin=gmail]').waitFor();
      assert.equal(await page.locator('[data-plugin=github]').count(), 0);
      await page.getByTitle('Show available plugins').click();
      await page.setViewportSize({ width: 840, height: 690 });
      for (const provider of providers.filter((p) => p !== 'github' && !/^(gmail|google|outlook)/.test(p))) {
        await page.locator('[data-plugin=' + provider + ']').click();
        await checkSetupFooter();
        if (provider === 'grafana' || provider === 'slack') {
          await page.locator('.token-alternative summary').click();
          if (provider === 'grafana')
            await page.locator('#instance-url').fill('https://fixture.invalid');
          const token = page.locator('#provider-token');
          assert.equal(await token.getAttribute('type'), 'password');
          await token.fill('bad');
          await page.locator('form.plugin-token button').click();
          await page.getByText('Fixture authorization failed').waitFor();
          assert.equal(await token.inputValue(), '');
        }
        if (/^(google|outlook|gmail|slack)/.test(provider)) {
          await page.locator('#public-client').fill('1.2');
        } else {
          await page.getByText(/may register HITR/).waitFor();
        }
        if (provider === 'googledrive')
          await page.getByText('Include Docs, Sheets and Slides').click();
        await page.getByText('Continue in browser').click();
        if (provider === 'grafana') {
          await page.getByPlaceholder('Find a tool').fill('missing-entry');
          await page.getByText('No matching tools.').waitFor();
          await page.getByPlaceholder('Find a tool').clear();
        }
        const switches = page.locator('.plugin-tool [role=switch]');
        await switches.first().waitFor();
        await checkConnectedFooter();
        await switches.first().click();
        await page.locator('.plugin-tool [aria-checked=true]').waitFor();
        await switches.last().click();
        await page.locator('.plugin-confirm').getByText('Cancel').click();
        await page.getByTitle(/^Refresh .* tools$/).click();
        await page.getByText('Disconnect', { exact: true }).click();
        await page.locator('.plugin-confirm .plugin-action').click();
        await page.getByText('Uninstall', { exact: true }).click();
        await page.locator('.plugin-confirm .plugin-action').click();
      }
      await page.locator('#workspace-agent-access-tab').click();
      const ai = page.getByRole('region', { name: 'AI providers' });
      const choose = name => ai.getByRole('button', { name, exact: true }).click();
      await ai.getByRole('button', { name: 'Off', pressed: true }).waitFor();
      await choose('Claude Code');
      await ai.getByText('claude auth login').waitFor();
      await page.evaluate(() => { window.agentStatus.claude = 'missing'; });
      await choose('Refresh sign-in');
      await ai.getByText('CLI not found').waitFor();
      await choose('Codex');
      await ai.getByText('Signed in', { exact: true }).waitFor();
      const model = ai.getByRole('combobox', { name: 'Model', exact: true });
      await model.selectOption({ label: 'GPT Fixture' });
      await choose('Save provider');
      await ai.getByText('Provider settings saved.').waitFor();
      assert.equal(await page.evaluate(() => window.agentSettings.codex_model), 'gpt-fixture');
      await page.evaluate(() => { window.agentStatus.claude = 'signed_in'; });
      await choose('Claude Code');
      await model.selectOption({ label: 'Opus' });
      await choose('Save provider');
      await ai.getByText('Provider settings saved.').waitFor();
      assert.equal(await page.evaluate(() => window.agentSettings.claude_model), 'opus[1m]');
      await page.evaluate(() => { window.agentModels.codex = null; });
      await choose('Codex');
      await ai.getByText(/Model list unavailable/).waitFor();
      assert.equal(await model.inputValue(), 'gpt-fixture');
      await page.evaluate(() => { window.agentModels.codex = [{ id: 'gpt-fixture', name: 'GPT Fixture' }]; });
      await choose('Refresh sign-in');
      await model.locator('option', { hasText: 'GPT Fixture' }).waitFor({ state: 'attached' });
      assert.equal(await model.inputValue(), 'gpt-fixture');
      await model.selectOption({ label: 'Default model' });
      await model.selectOption({ label: 'Custom model…' });
      await ai.getByLabel('Custom model ID').fill('fixture-model');
      await choose('Save provider');
      await ai.getByText('Provider settings saved.').waitFor();
      assert.equal(await page.evaluate(() => window.agentTests), 0);
      await choose('Test connection');
      await ai.getByText('Connection verified.').waitFor();
      assert.equal(await page.evaluate(() => window.agentTests), 1);
      await pluginsTab.click();
      await page.locator('#workspace-agent-access-tab').click();
      await ai.getByText('Signed in', { exact: true }).waitFor();
      assert.equal(await model.inputValue(), 'fixture-model');
      await page.evaluate(() => { window.suggestionMode = true; });
      await page.locator('#workspace-notes-tab').click();
      await page.getByRole('button', { name: 'Find suggestions' }).click();
      const dialog = page.getByRole('dialog', { name: 'Suggested notes' });
      const generate = dialog.getByText('Generate suggestions');
      await dialog.getByLabel('Slack', { exact: true }).waitFor();
      assert.ok(await generate.isDisabled());
      assert.ok(await dialog.getByLabel('Grafana', { exact: true }).isDisabled());
      assert.equal(await dialog.getByLabel('Notion', { exact: true }).count(), 0);
      await dialog.getByText('Select all', { exact: true }).click();
      assert.equal(await dialog.locator('input:checked').count(), 3);
      await dialog.getByText('Clear selection').click();
      assert.ok(await generate.isDisabled());
      await dialog.getByLabel('Slack', { exact: true }).check();
      await dialog.getByLabel('Linear', { exact: true }).check();
      const prompt = dialog.getByLabel('What should Codex look for?');
      await prompt.fill('  ');
      assert.ok(await generate.isDisabled());
      await prompt.fill('Find assignments for this week');
      assert.equal(await page.evaluate(() => window.suggestionRequest), undefined);
      await page.evaluate(() => { window.pauseScan = true; });
      await generate.click();
      await dialog.getByText('Cancel').click();
      await dialog.getByText('Suggestion scan cancelled.').waitFor();
      await page.evaluate(() => { window.pauseScan = false; });
      await generate.click();
      await dialog.getByText('Open in Slack', {exact: false}).click();
      assert.equal(await page.evaluate(() => window.openedSource), 'https://team.slack.com/archives/C123/p100');
      const request = await page.evaluate(() => window.suggestionRequest);
      assert.equal(request.settings.selected, 'codex');
      assert.deepEqual(request.providers, ['slack', 'linear']);
      assert.equal(request.revision, 9);
      assert.equal(request.prompt, 'Find assignments for this week');
      await dialog.getByText('Linear', { exact: true }).waitFor();
      assert.equal(await dialog.getByText('Open in Linear').count(), 0);
      await dialog.getByText('Dismiss').first().click();
      const tasks = dialog.getByLabel('Task', {exact: true});
      await tasks.first().fill('Review docs');
      await page.evaluate(() => { window.rejectSave = true; });
      await dialog.getByText('Accept as note').first().click();
      await dialog.getByText(/Fixture save failed/).waitFor();
      assert.equal(await tasks.count(), 2);
      await page.evaluate(() => { window.rejectSave = false; });
      await dialog.getByText('Accept as note').first().click();
      await tasks.nth(1).waitFor({state: 'detached'});
      assert.equal(await tasks.count(), 1);
      assert.equal(await tasks.inputValue(), 'Confirm deadline');
      await dialog.getByText('Done', {exact: true}).click();
      await dialog.waitFor({state: 'hidden'});
      assert.equal(await page.evaluate(() => window.accepted.title), 'Review docs');
      await page.locator('#note-editor [data-task-id="suggested-2"]').waitFor();
      await page.evaluate(() => { window.suggestionMode = false; });
      await page.locator('#workspace-agent-access-tab').click();
      await choose('Off');
      await choose('Save provider');
      await ai.getByText('Provider settings saved.').waitFor();
      assert.equal(await page.evaluate(() => window.agentSettings.selected ?? null), null);
      await page.getByLabel('Agent configuration format').selectOption('codex');
      await page.getByText('[mcp_servers.hitr]', { exact: true }).waitFor();
      await page.getByLabel('Agent configuration format').selectOption('json');
      await page.getByText('{"mcpServers":{}}', { exact: true }).waitFor();
      await page
        .locator('.agent-plugins button')
        .filter({ hasText: 'GitHub' })
        .click();
      await page.getByTitle('Refresh GitHub tools').waitFor();
      assert.deepEqual(errors, []);
      console.log(
        'Plugin browser fixture passed for',
        providers.length,
        'providers',
      );
    } catch (e) {
      console.error(errors.slice(0, 3));
      if (!page.isClosed()) {
        const text = await page.locator('body').innerText({ timeout: 1000 }).catch(() => '');
        console.error(text.slice(-900));
      }
      throw e;
    }
  } finally {
    server.close();
    await browser.close();
  }
}
run().catch((e) => {
  console.error(e.message);
  process.exitCode = 1;
});
