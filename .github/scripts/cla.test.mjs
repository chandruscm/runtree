import test from 'node:test';
import assert from 'node:assert/strict';

import {
  CLA_VERSION,
  COMMENT_MARKER,
  SIGN_PHRASE,
  SIGNATURES_BRANCH,
  SIGNATURES_PATH,
  STATUS_CONTEXT,
  collectPrAuthors,
  evaluateAuthors,
  isRecheckComment,
  isSignComment,
  runClaCheck,
} from './cla.mjs';

function createMockGithub({
  pr,
  commits = [],
  signatures = null,
  comments = [],
} = {}) {
  const state = {
    branchExists: signatures !== null,
    fileSha: signatures !== null ? 'sig-sha-1' : null,
    signatures: signatures ? structuredClone(signatures) : null,
    comments: structuredClone(comments),
    statuses: [],
    createdRefs: [],
    fileUpdates: [],
  };

  const github = {
    rest: {
      pulls: {
        async get() {
          return { data: pr };
        },
        listCommits: Symbol('listCommits'),
      },
      issues: {
        listComments: Symbol('listComments'),
        async createComment({ body }) {
          const item = { id: state.comments.length + 1, body };
          state.comments.push(item);
          return { data: item };
        },
        async updateComment({ comment_id, body }) {
          const target = state.comments.find((c) => c.id === comment_id);
          assert.ok(target, `comment ${comment_id} should exist`);
          target.body = body;
          return { data: target };
        },
      },
      repos: {
        async getContent({ path, ref }) {
          assert.equal(path, SIGNATURES_PATH);
          assert.equal(ref, SIGNATURES_BRANCH);
          if (!state.branchExists) {
            const err = new Error('Not Found');
            err.status = 404;
            throw err;
          }
          return {
            data: {
              type: 'file',
              sha: state.fileSha,
              content: Buffer.from(JSON.stringify(state.signatures), 'utf8').toString('base64'),
            },
          };
        },
        async createOrUpdateFileContents({ path, branch, content, message }) {
          assert.equal(path, SIGNATURES_PATH);
          assert.equal(branch, SIGNATURES_BRANCH);
          state.signatures = JSON.parse(Buffer.from(content, 'base64').toString('utf8'));
          state.fileSha = `sig-sha-${state.fileUpdates.length + 2}`;
          state.fileUpdates.push({ message, signatures: structuredClone(state.signatures) });
          return { data: { content: { sha: state.fileSha } } };
        },
        async createCommitStatus(payload) {
          state.statuses.push(payload);
          return { data: payload };
        },
      },
      git: {
        async createBlob({ content }) {
          state._pendingContent = content;
          return { data: { sha: 'blob-sha-1' } };
        },
        async createTree() {
          return { data: { sha: 'tree-sha-1' } };
        },
        async createCommit({ parents }) {
          assert.deepEqual(parents, []);
          return { data: { sha: 'commit-sha-1' } };
        },
        async createRef({ ref, sha }) {
          assert.equal(ref, `refs/heads/${SIGNATURES_BRANCH}`);
          state.branchExists = true;
          state.fileSha = 'sig-sha-orphan';
          state.signatures = JSON.parse(state._pendingContent);
          state.createdRefs.push({ ref, sha });
          return { data: { ref } };
        },
      },
    },
    async paginate(endpoint) {
      if (endpoint === github.rest.pulls.listCommits) {
        return commits;
      }
      if (endpoint === github.rest.issues.listComments) {
        return state.comments;
      }
      throw new Error(`Unexpected paginate endpoint: ${String(endpoint)}`);
    },
  };

  return { github, state };
}

function createCore() {
  const logs = [];
  return {
    logs,
    info(msg) {
      logs.push(msg);
    },
  };
}

test('comment matching handles whitespace, casing, trailing period, and rejects substrings', () => {
  assert.equal(isSignComment(SIGN_PHRASE), true);
  assert.equal(isSignComment(`  ${SIGN_PHRASE}. \n`), true);
  assert.equal(isSignComment(SIGN_PHRASE.toLowerCase()), true);
  assert.equal(isSignComment(`I disagree. ${SIGN_PHRASE}`), false);

  assert.equal(isRecheckComment('recheck'), true);
  assert.equal(isRecheckComment('  Recheck.  \n'), true);
  assert.equal(isRecheckComment('please recheck this'), false);
});

test('maintainer PRs and agent commits authored by chandruscm pass silently without comments', async () => {
  const pr = {
    number: 12,
    state: 'open',
    user: { login: 'chandruscm', id: 7499644 },
    head: { sha: 'abc1234' },
    base: { ref: 'main' },
  };
  const commits = [
    {
      sha: '1111111aaaaaaaa',
      author: { login: 'chandruscm', id: 7499644 },
      commit: {
        message: 'feat: agent change\n\nCo-authored-by: Claude <noreply@anthropic.com>',
        author: { email: '7499644+chandruscm@users.noreply.github.com' },
      },
    },
  ];
  const { github, state } = createMockGithub({ pr, commits });

  const result = await runClaCheck({
    github,
    core: createCore(),
    context: {
      eventName: 'pull_request_target',
      repo: { owner: 'chandruscm', repo: 'runtree' },
      payload: {
        pull_request: { number: 12 },
        repository: { default_branch: 'main' },
      },
    },
  });

  assert.equal(result.passed, true);
  assert.equal(state.comments.length, 0);
  assert.equal(state.createdRefs.length, 0);
  assert.equal(state.statuses.length, 1);
  assert.equal(state.statuses[0].context, STATUS_CONTEXT);
  assert.equal(state.statuses[0].state, 'success');
  assert.equal(state.statuses[0].sha, 'abc1234');
});

test('dependabot PR passes silently without comments', async () => {
  const pr = {
    number: 13,
    state: 'open',
    user: { login: 'dependabot[bot]', id: 49699333 },
    head: { sha: 'def5678' },
    base: { ref: 'main' },
  };
  const commits = [
    {
      sha: '2222222bbbbbbbb',
      author: { login: 'dependabot[bot]', id: 49699333 },
      commit: { author: { email: '49699333+dependabot[bot]@users.noreply.github.com' } },
    },
  ];
  const { github, state } = createMockGithub({ pr, commits });

  const result = await runClaCheck({
    github,
    core: createCore(),
    context: {
      eventName: 'pull_request_target',
      repo: { owner: 'chandruscm', repo: 'runtree' },
      payload: {
        pull_request: { number: 13 },
        repository: { default_branch: 'main' },
      },
    },
  });

  assert.equal(result.passed, true);
  assert.equal(state.comments.length, 0);
  assert.equal(state.statuses[0].state, 'success');
});

test('commit with unlinked email fails with clear SHA guidance', async () => {
  const pr = {
    number: 14,
    state: 'open',
    user: { login: 'chandruscm', id: 7499644 },
    head: { sha: 'bad9999' },
    base: { ref: 'main' },
  };
  const commits = [
    {
      sha: 'deadbeef1234567',
      author: null,
      commit: { author: { email: 'agent@local.invalid' } },
    },
  ];
  const { github, state } = createMockGithub({ pr, commits });

  const result = await runClaCheck({
    github,
    core: createCore(),
    context: {
      eventName: 'pull_request_target',
      repo: { owner: 'chandruscm', repo: 'runtree' },
      payload: {
        pull_request: { number: 14 },
        repository: { default_branch: 'main' },
      },
    },
  });

  assert.equal(result.passed, false);
  assert.equal(state.statuses[0].state, 'failure');
  assert.equal(state.comments.length, 1);
  assert.match(state.comments[0].body, /deadbee/);
  assert.match(state.comments[0].body, /agent@local\.invalid/);
});

test('external contributor lifecycle: prompt -> sign -> orphan branch created -> subsequent PR passes', async () => {
  const pr = {
    number: 20,
    state: 'open',
    user: { login: 'alice', id: 1001 },
    head: { sha: 'aaa1111' },
    base: { ref: 'main' },
  };
  const commits = [
    {
      sha: '3333333cccccccc',
      author: { login: 'alice', id: 1001 },
      commit: { author: { email: 'alice@example.com' } },
    },
  ];
  const { github, state } = createMockGithub({ pr, commits });

  // 1. PR opened: fails and posts one comment
  const openRes = await runClaCheck({
    github,
    core: createCore(),
    context: {
      eventName: 'pull_request_target',
      repo: { owner: 'chandruscm', repo: 'runtree' },
      payload: {
        pull_request: { number: 20 },
        repository: { default_branch: 'main' },
      },
    },
  });
  assert.equal(openRes.passed, false);
  assert.equal(state.statuses.at(-1).state, 'failure');
  assert.equal(state.comments.length, 1);
  assert.match(state.comments[0].body, /@alice/);

  // 2. Non-author tries to sign on Alice's behalf: ignored
  const spoofRes = await runClaCheck({
    github,
    core: createCore(),
    context: {
      eventName: 'issue_comment',
      repo: { owner: 'chandruscm', repo: 'runtree' },
      payload: {
        issue: { number: 20, pull_request: {} },
        comment: { body: SIGN_PHRASE, user: { login: 'mallory', id: 9999, type: 'User' } },
        repository: { default_branch: 'main' },
      },
    },
  });
  assert.equal(spoofRes.passed, false);
  assert.equal(state.createdRefs.length, 0);
  assert.equal(state.comments.length, 1);

  // 3. Alice signs: orphan cla-signatures branch created, comment updated, status turns green
  const signRes = await runClaCheck({
    github,
    core: createCore(),
    now: () => '2027-01-01T12:00:00.000Z',
    context: {
      eventName: 'issue_comment',
      repo: { owner: 'chandruscm', repo: 'runtree' },
      payload: {
        issue: { number: 20, pull_request: {} },
        comment: { body: `  ${SIGN_PHRASE}. `, user: { login: 'alice', id: 1001, type: 'User' } },
        repository: { default_branch: 'main' },
      },
    },
  });
  assert.equal(signRes.passed, true);
  assert.equal(state.createdRefs.length, 1);
  assert.equal(state.signatures.signedContributors.length, 1);
  assert.deepEqual(state.signatures.signedContributors[0], {
    login: 'alice',
    userId: 1001,
    claVersion: CLA_VERSION,
    prNumber: 20,
    signedAt: '2027-01-01T12:00:00.000Z',
  });
  assert.equal(state.statuses.at(-1).state, 'success');
  assert.equal(state.comments.length, 1);
  assert.match(state.comments[0].body, new RegExp(COMMENT_MARKER));
  assert.match(state.comments[0].body, /All contributors have signed/);

  // 4. Subsequent PR from Alice (even after username rename with same userId) passes cleanly
  const collected = collectPrAuthors(
    { user: { login: 'alice-renamed', id: 1001 } },
    [{ sha: '4444444', author: { login: 'alice-renamed', id: 1001 } }]
  );
  const eval2 = evaluateAuthors(collected, state.signatures.signedContributors);
  assert.equal(eval2.passed, true);
  assert.equal(eval2.unsigned.length, 0);
});

test('non-PR issue comments and closed PRs are skipped safely', async () => {
  const { github, state } = createMockGithub({
    pr: {
      number: 30,
      state: 'closed',
      user: { login: 'alice', id: 1001 },
      head: { sha: 'ccc3333' },
      base: { ref: 'main' },
    },
  });

  const issueRes = await runClaCheck({
    github,
    core: createCore(),
    context: {
      eventName: 'issue_comment',
      repo: { owner: 'chandruscm', repo: 'runtree' },
      payload: {
        issue: { number: 5 },
        comment: { body: SIGN_PHRASE, user: { login: 'alice', id: 1001, type: 'User' } },
      },
    },
  });
  assert.equal(issueRes.skipped, true);

  const closedRes = await runClaCheck({
    github,
    core: createCore(),
    context: {
      eventName: 'issue_comment',
      repo: { owner: 'chandruscm', repo: 'runtree' },
      payload: {
        issue: { number: 30, pull_request: {} },
        comment: { body: 'recheck', user: { login: 'alice', id: 1001, type: 'User' } },
      },
    },
  });
  assert.equal(closedRes.skipped, true);
  assert.equal(state.statuses.length, 0);
});
