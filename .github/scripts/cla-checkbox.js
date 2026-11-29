// CLA check for pull requests: the author accepts the Contributor License
// Agreement by ticking a box in the pull request description (see
// .github/PULL_REQUEST_TEMPLATE.md and CLA.md).
//
// Runs from .github/workflows/cla-checkbox.yml through actions/github-script.
// It only reads the pull request description from the event payload and never
// runs code from the pull request. The decision logic is plain functions, so it
// can be tested locally: `node --test .github/scripts/`.
'use strict';

const OWNER = 'wehrwolfmann';
const MARKER = '<!-- cla-checkbox -->';
const CLA_URL = 'https://github.com/wehrwolfmann/rexon/blob/main/CLA.md';
const TEMPLATE_URL =
  'https://github.com/wehrwolfmann/rexon/blob/main/.github/PULL_REQUEST_TEMPLATE.md';

// A task list item "- [ ] I agree to the [Contributor License Agreement]...".
// The bullet may be -, * or +; the box may be [ ], [x] or [X]; the link may
// have been turned into plain text.
const CLA_ITEM =
  /^[ \t]*[-*+][ \t]+\[([ xX])\][ \t]+I agree to the \[?Contributor License Agreement\b/gim;

// Returns 'accepted', 'unticked' or 'missing'.
// Drop fenced code blocks (``` or ~~~, up to three spaces of indent): GitHub
// renders a "- [x]" line inside them as plain code, not as a ticked box.
// An unclosed fence runs to the end of the text, as in CommonMark.
function stripFencedBlocks(text) {
  const out = [];
  let fence = null;
  for (const line of text.split(/\r?\n/)) {
    const open = /^ {0,3}(`{3,}|~{3,})/.exec(line);
    if (fence) {
      const close = /^ {0,3}(`{3,}|~{3,})[ \t]*$/.exec(line);
      if (close && close[1][0] === fence[0] && close[1].length >= fence.length) fence = null;
      continue;
    }
    if (open && !(open[1][0] === '`' && line.slice(line.indexOf(open[1]) + open[1].length).includes('`'))) {
      fence = open[1];
      continue;
    }
    out.push(line);
  }
  return out.join('\n');
}

function claState(body) {
  // A box inside an HTML comment or a code block is not a box and does not count.
  const text = stripFencedBlocks(String(body || '').replace(/<!--[\s\S]*?-->/g, ''));
  let found = false;
  for (const match of text.matchAll(CLA_ITEM)) {
    found = true;
    if (match[1] !== ' ') return 'accepted';
  }
  return found ? 'unticked' : 'missing';
}

// The owner and bots (dependabot, github-actions) do not need to accept.
function isExempt(user) {
  if (!user) return false;
  const login = String(user.login || '').toLowerCase();
  return login === OWNER || user.type === 'Bot' || login.endsWith('[bot]');
}

function commentBody(state) {
  if (state === 'accepted') {
    return `${MARKER}\nThanks, the CLA box is ticked.`;
  }
  const lines = [
    MARKER,
    'Please tick the CLA box in the PR description — it takes a second, you keep your copyright.',
    '',
  ];
  if (state === 'missing') {
    lines.push(
      'The box seems to be gone from the description. Paste this line back and tick it:',
      '',
      '```',
      `- [x] I agree to the [Contributor License Agreement](${CLA_URL}). I keep the copyright to my work.`,
      '```',
    );
  } else {
    lines.push(
      `It is the last line of the [pull request template](${TEMPLATE_URL}): ` +
        `edit the description and turn \`[ ]\` into \`[x]\`.`,
    );
  }
  return lines.join('\n');
}

// Entry point for actions/github-script.
async function run({ github, context, core }) {
  const pr = context.payload.pull_request;
  if (!pr) {
    core.setFailed('cla-checkbox: no pull request in the event payload');
    return;
  }
  if (isExempt(pr.user)) {
    core.info(`CLA: ${pr.user.login} does not need to accept the CLA.`);
    return;
  }

  const state = claState(pr.body);
  const { owner, repo } = context.repo;
  const comments = await github.paginate(github.rest.issues.listComments, {
    owner,
    repo,
    issue_number: pr.number,
    per_page: 100,
  });
  const ours = comments.find(
    (c) => c.user && c.user.type === 'Bot' && String(c.body || '').startsWith(MARKER),
  );

  // One comment per pull request: created on the first failure, then edited.
  // A ticked box only touches the comment if there already is one.
  const body = commentBody(state);
  if (ours) {
    if (ours.body !== body) {
      await github.rest.issues.updateComment({ owner, repo, comment_id: ours.id, body });
    }
  } else if (state !== 'accepted') {
    await github.rest.issues.createComment({ owner, repo, issue_number: pr.number, body });
  }

  if (state === 'accepted') {
    core.info('CLA: the box is ticked.');
  } else {
    core.setFailed(`CLA: the box in the pull request description is ${state}.`);
  }
}

module.exports = {
  stripFencedBlocks, claState, isExempt, commentBody, run, MARKER };
