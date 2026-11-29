// Local tests for the CLA box check: `node --test .github/scripts/`.
'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { claState, isExempt, commentBody, run, MARKER } = require('./cla-checkbox.js');

const template = fs.readFileSync(
  path.join(__dirname, '..', 'PULL_REQUEST_TEMPLATE.md'),
  'utf8',
);
const tick = (body, box) => body.replace(/\[ \](?= I agree to the)/, box);

test('the untouched template is unticked', () => {
  assert.equal(claState(template), 'unticked');
});

test('ticked with x or X is accepted', () => {
  assert.equal(claState(tick(template, '[x]')), 'accepted');
  assert.equal(claState(tick(template, '[X]')), 'accepted');
});

test('Windows line endings and other bullets', () => {
  assert.equal(claState(tick(template, '[x]').replace(/\n/g, '\r\n')), 'accepted');
  assert.equal(
    claState('* [x] I agree to the Contributor License Agreement. I keep the copyright.'),
    'accepted',
  );
});

test('other ticked boxes do not count', () => {
  const body = template.replace(/- \[ \] `cd rust/g, '- [x] `cd rust');
  assert.equal(claState(body), 'unticked');
});

test('removed line, empty or null body is missing', () => {
  const removed = template
    .split('\n')
    .filter((l) => !l.includes('Contributor License Agreement'))
    .join('\n');
  assert.equal(claState(removed), 'missing');
  assert.equal(claState(''), 'missing');
  assert.equal(claState(null), 'missing');
});

test('a ticked box inside an HTML comment or in plain text does not count', () => {
  assert.equal(
    claState('<!-- - [x] I agree to the [Contributor License Agreement](x) -->'),
    'missing',
  );
  assert.equal(claState('I agree to the Contributor License Agreement [x]'), 'missing');
});

test('owner and bots are exempt', () => {
  assert.ok(isExempt({ login: 'wehrwolfmann', type: 'User' }));
  assert.ok(isExempt({ login: 'Wehrwolfmann', type: 'User' }));
  assert.ok(isExempt({ login: 'dependabot[bot]', type: 'Bot' }));
  assert.ok(!isExempt({ login: 'someone', type: 'User' }));
  assert.ok(!isExempt(null));
});

test('comment texts carry the marker', () => {
  for (const state of ['accepted', 'unticked', 'missing']) {
    assert.ok(commentBody(state).startsWith(MARKER));
  }
  assert.match(commentBody('unticked'), /Please tick the CLA box/);
  assert.match(commentBody('missing'), /- \[x\] I agree to the \[Contributor License Agreement\]/);
});

// A fake GitHub client that keeps comments in memory.
function fakeRun(body, login = 'someone', comments = []) {
  const calls = { created: 0, updated: 0, failed: null };
  let nextId = 100;
  const github = {
    rest: {
      issues: {
        listComments: 'listComments',
        createComment: async ({ body }) => {
          calls.created++;
          comments.push({ id: nextId++, user: { type: 'Bot' }, body });
        },
        updateComment: async ({ comment_id, body }) => {
          calls.updated++;
          comments.find((c) => c.id === comment_id).body = body;
        },
      },
    },
    paginate: async () => comments.slice(),
  };
  const context = {
    repo: { owner: 'wehrwolfmann', repo: 'rexon' },
    payload: { pull_request: { number: 7, body, user: { login, type: 'User' } } },
  };
  const core = { info() {}, setFailed: (m) => (calls.failed = m) };
  return run({ github, context, core }).then(() => ({ calls, comments }));
}

test('run: one comment, edited instead of repeated', async () => {
  const comments = [{ id: 1, user: { type: 'User' }, body: 'Nice change!' }];
  let r = await fakeRun(template, 'someone', comments);
  assert.equal(r.calls.created, 1);
  assert.ok(r.calls.failed);

  // Pushing again with the box still unticked: nothing new is posted.
  r = await fakeRun(template, 'someone', comments);
  assert.equal(r.calls.created, 0);
  assert.equal(r.calls.updated, 0);
  assert.ok(r.calls.failed);

  // The author ticks the box: the same comment is edited, the check passes.
  r = await fakeRun(tick(template, '[x]'), 'someone', comments);
  assert.equal(r.calls.created, 0);
  assert.equal(r.calls.updated, 1);
  assert.equal(r.calls.failed, null);
  assert.equal(comments.length, 2);
  assert.match(comments[1].body, /Thanks/);
});

test('run: ticked from the start posts nothing; the owner is not checked', async () => {
  let r = await fakeRun(tick(template, '[x]'));
  assert.equal(r.calls.created, 0);
  assert.equal(r.calls.failed, null);
  r = await fakeRun('', 'wehrwolfmann');
  assert.equal(r.calls.created, 0);
  assert.equal(r.calls.failed, null);
});

test('a ticked box inside a fenced code block does not count', () => {
  const line = '- [x] I agree to the [Contributor License Agreement](x). I keep the copyright to my work.';
  assert.strictEqual(claState('```\n' + line + '\n```'), 'missing');
  assert.strictEqual(claState('~~~md\n' + line + '\n~~~'), 'missing');
  assert.strictEqual(claState('```\n' + line), 'missing'); // unclosed fence
  const unticked = line.replace('[x]', '[ ]');
  assert.strictEqual(claState('```\n' + line + '\n```\n' + unticked), 'unticked');
  assert.strictEqual(claState('````\n```\n' + line + '\n````\n' + line), 'accepted');
});
