export const CLA_VERSION = '1.0';
export const SIGN_PHRASE = 'I have read the CLA Document and I hereby sign the CLA';
export const RECHECK_PHRASE = 'recheck';
export const SIGNATURES_BRANCH = 'cla-signatures';
export const SIGNATURES_PATH = 'signatures.json';
export const STATUS_CONTEXT = 'license/cla';
export const COMMENT_MARKER = '<!-- runtree-cla-bot -->';

export const ALLOWLIST = new Set([
  'chandruscm',
  'dependabot[bot]',
  'github-actions[bot]',
]);

export function normalizeComment(body) {
  if (typeof body !== 'string') {
    return '';
  }
  return body
    .trim()
    .replace(/\s+/g, ' ')
    .replace(/\.+$/, '')
    .trim()
    .toLowerCase();
}

export function isSignComment(body) {
  return normalizeComment(body) === normalizeComment(SIGN_PHRASE);
}

export function isRecheckComment(body) {
  return normalizeComment(body) === RECHECK_PHRASE;
}

export function isAllowlisted(login, allowlist = ALLOWLIST) {
  if (typeof login !== 'string' || login.length === 0) {
    return false;
  }
  return allowlist.has(login.toLowerCase());
}

/**
 * Collect the PR opener and all commit authors from paginated PR commits.
 * Co-authored-by trailers are intentionally not parsed.
 */
export function collectPrAuthors(pr, commits) {
  const byKey = new Map();
  const unlinkedCommits = [];

  const addUser = (user) => {
    if (!user || typeof user.login !== 'string' || user.login.length === 0) {
      return;
    }
    const key = user.login.toLowerCase();
    if (!byKey.has(key)) {
      byKey.set(key, {
        login: user.login,
        id: typeof user.id === 'number' ? user.id : null,
      });
    }
  };

  addUser(pr?.user);

  for (const commit of commits || []) {
    if (commit?.author?.login) {
      addUser(commit.author);
    } else {
      unlinkedCommits.push({
        sha: typeof commit?.sha === 'string' ? commit.sha.slice(0, 7) : 'unknown',
        email: commit?.commit?.author?.email || 'unknown',
      });
    }
  }

  return {
    authors: [...byKey.values()],
    unlinkedCommits,
  };
}

export function hasSignedCla(author, signedContributors, claVersion = CLA_VERSION) {
  const loginLower = author.login.toLowerCase();
  return (signedContributors || []).some((entry) => {
    if (!entry || entry.claVersion !== claVersion) {
      return false;
    }
    if (typeof author.id === 'number' && typeof entry.userId === 'number') {
      return entry.userId === author.id;
    }
    return typeof entry.login === 'string' && entry.login.toLowerCase() === loginLower;
  });
}

export function evaluateAuthors(
  { authors, unlinkedCommits },
  signedContributors,
  { allowlist = ALLOWLIST, claVersion = CLA_VERSION } = {}
) {
  const nonAllowlisted = authors.filter((a) => !isAllowlisted(a.login, allowlist));
  const unsigned = nonAllowlisted.filter(
    (a) => !hasSignedCla(a, signedContributors, claVersion)
  );
  const allAllowlisted = unlinkedCommits.length === 0 && nonAllowlisted.length === 0;
  const passed = unlinkedCommits.length === 0 && unsigned.length === 0;

  return {
    passed,
    allAllowlisted,
    unsigned,
    unlinkedCommits,
  };
}

export function buildCommentBody({ evaluation, claUrl, claVersion = CLA_VERSION }) {
  if (evaluation.passed) {
    return [
      COMMENT_MARKER,
      `All contributors have signed the [runtree CLA (v${claVersion})](${claUrl}). Thank you!`,
    ].join('\n');
  }

  const lines = [
    COMMENT_MARKER,
    `Thank you for your pull request! Before we can merge, please address the following [CLA (v${claVersion})](${claUrl}) requirement(s):`,
    '',
  ];

  if (evaluation.unsigned.length > 0) {
    const mentions = evaluation.unsigned.map((u) => `@${u.login}`).join(', ');
    lines.push(
      `- **CLA signature needed from:** ${mentions}`,
      '',
      `Please review [CLA.md](${claUrl}) and post the following exact comment on this pull request to sign (you only need to do this once):`,
      '',
      '```text',
      SIGN_PHRASE,
      '```',
      ''
    );
  }

  if (evaluation.unlinkedCommits.length > 0) {
    lines.push(
      '- **Commits with an email not linked to a GitHub account:**',
      ...evaluation.unlinkedCommits.map((c) => `  - \`${c.sha}\` (\`${c.email}\`)`),
      '',
      'Link that email address to your GitHub account (or amend the commit author to a GitHub-linked email), then push or comment `recheck`.',
      ''
    );
  }

  lines.push(
    'If you have already resolved this, comment `recheck` to re-run the check.'
  );

  return lines.join('\n');
}

async function readSignaturesFile(github, owner, repo) {
  try {
    const res = await github.rest.repos.getContent({
      owner,
      repo,
      path: SIGNATURES_PATH,
      ref: SIGNATURES_BRANCH,
    });
    if (Array.isArray(res.data) || res.data.type !== 'file') {
      throw new Error(`${SIGNATURES_PATH} on ${SIGNATURES_BRANCH} is not a file`);
    }
    const raw = Buffer.from(res.data.content, 'base64').toString('utf8');
    const parsed = JSON.parse(raw);
    const signedContributors = Array.isArray(parsed.signedContributors)
      ? parsed.signedContributors
      : [];
    return {
      branchExists: true,
      fileSha: res.data.sha,
      data: {
        version: typeof parsed.version === 'number' ? parsed.version : 1,
        signedContributors,
      },
    };
  } catch (err) {
    if (err && err.status === 404) {
      return {
        branchExists: false,
        fileSha: null,
        data: {
          version: 1,
          signedContributors: [],
        },
      };
    }
    throw err;
  }
}

async function createOrphanSignaturesBranch(github, owner, repo, content, message) {
  const blob = await github.rest.git.createBlob({
    owner,
    repo,
    content,
    encoding: 'utf-8',
  });
  const tree = await github.rest.git.createTree({
    owner,
    repo,
    tree: [
      {
        path: SIGNATURES_PATH,
        mode: '100644',
        type: 'blob',
        sha: blob.data.sha,
      },
    ],
  });
  const commit = await github.rest.git.createCommit({
    owner,
    repo,
    message,
    tree: tree.data.sha,
    parents: [],
  });
  await github.rest.git.createRef({
    owner,
    repo,
    ref: `refs/heads/${SIGNATURES_BRANCH}`,
    sha: commit.data.sha,
  });
}

async function recordSignature(github, owner, repo, entry) {
  const message = `Record CLA v${entry.claVersion} signature for @${entry.login} (#${entry.prNumber})`;

  for (let attempt = 0; attempt < 2; attempt += 1) {
    const state = await readSignaturesFile(github, owner, repo);
    if (
      hasSignedCla(
        { login: entry.login, id: entry.userId },
        state.data.signedContributors,
        entry.claVersion
      )
    ) {
      return state.data.signedContributors;
    }

    const updated = {
      version: state.data.version,
      signedContributors: [...state.data.signedContributors, entry],
    };
    const serialized = `${JSON.stringify(updated, null, 2)}\n`;

    try {
      if (!state.branchExists) {
        await createOrphanSignaturesBranch(github, owner, repo, serialized, message);
      } else {
        await github.rest.repos.createOrUpdateFileContents({
          owner,
          repo,
          path: SIGNATURES_PATH,
          branch: SIGNATURES_BRANCH,
          message,
          content: Buffer.from(serialized, 'utf8').toString('base64'),
          ...(state.fileSha ? { sha: state.fileSha } : {}),
        });
      }
      return updated.signedContributors;
    } catch (err) {
      const isConflict = err && (err.status === 409 || err.status === 422);
      if (!isConflict || attempt === 1) {
        throw err;
      }
    }
  }

  return [];
}

async function findExistingBotComment(github, owner, repo, issueNumber) {
  const comments = await github.paginate(github.rest.issues.listComments, {
    owner,
    repo,
    issue_number: issueNumber,
    per_page: 100,
  });
  return comments.find(
    (c) => typeof c.body === 'string' && c.body.includes(COMMENT_MARKER)
  ) || null;
}

async function upsertBotComment(github, owner, repo, issueNumber, existingComment, body) {
  if (existingComment) {
    if (existingComment.body === body) {
      return;
    }
    await github.rest.issues.updateComment({
      owner,
      repo,
      comment_id: existingComment.id,
      body,
    });
  } else {
    await github.rest.issues.createComment({
      owner,
      repo,
      issue_number: issueNumber,
      body,
    });
  }
}

export async function runClaCheck({ github, context, core, now = () => new Date().toISOString() }) {
  const { owner, repo } = context.repo;
  const eventName = context.eventName;

  let pullNumber = null;
  let comment = null;

  if (eventName === 'pull_request_target' || eventName === 'pull_request') {
    pullNumber = context.payload.pull_request?.number ?? null;
  } else if (eventName === 'issue_comment') {
    if (!context.payload.issue?.pull_request) {
      core.info('Comment is not on a pull request; skipping.');
      return { skipped: true };
    }
    comment = context.payload.comment;
    if (!comment || comment.user?.type !== 'User') {
      core.info('Ignoring non-user comment.');
      return { skipped: true };
    }
    if (!isSignComment(comment.body) && !isRecheckComment(comment.body)) {
      core.info('Comment is neither a CLA signature nor a recheck request; skipping.');
      return { skipped: true };
    }
    pullNumber = context.payload.issue.number;
  } else {
    core.info(`Unsupported event ${eventName}; skipping.`);
    return { skipped: true };
  }

  if (!pullNumber) {
    core.info('No pull request number found; skipping.');
    return { skipped: true };
  }

  const { data: pr } = await github.rest.pulls.get({
    owner,
    repo,
    pull_number: pullNumber,
  });

  if (pr.state !== 'open') {
    core.info(`PR #${pullNumber} is ${pr.state}; skipping CLA check.`);
    return { skipped: true };
  }

  const defaultBranch =
    context.payload.repository?.default_branch || pr.base?.ref || 'main';
  const claUrl = `https://github.com/${owner}/${repo}/blob/${defaultBranch}/CLA.md`;

  const commits = await github.paginate(github.rest.pulls.listCommits, {
    owner,
    repo,
    pull_number: pullNumber,
    per_page: 100,
  });

  const collected = collectPrAuthors(pr, commits);
  const sigState = await readSignaturesFile(github, owner, repo);
  let signedContributors = sigState.data.signedContributors;

  if (comment && isSignComment(comment.body)) {
    const commenterLogin = comment.user.login;
    const commenterId = comment.user.id;
    const initialEval = evaluateAuthors(collected, signedContributors);
    const matchingUnsigned = initialEval.unsigned.find(
      (u) => u.login.toLowerCase() === commenterLogin.toLowerCase()
    );

    if (matchingUnsigned) {
      signedContributors = await recordSignature(github, owner, repo, {
        login: commenterLogin,
        userId: commenterId,
        claVersion: CLA_VERSION,
        prNumber: pullNumber,
        signedAt: now(),
      });
      core.info(`Recorded CLA v${CLA_VERSION} signature for @${commenterLogin}.`);
    } else {
      core.info(
        `Commenter @${commenterLogin} is not an unsigned author on PR #${pullNumber}; no signature recorded.`
      );
    }
  }

  const evaluation = evaluateAuthors(collected, signedContributors);
  const existingComment = await findExistingBotComment(github, owner, repo, pullNumber);

  if (evaluation.passed) {
    const description = evaluation.allAllowlisted
      ? 'Maintainer / allowlisted contributor'
      : `All contributors have signed the CLA (v${CLA_VERSION})`;

    await github.rest.repos.createCommitStatus({
      owner,
      repo,
      sha: pr.head.sha,
      state: 'success',
      context: STATUS_CONTEXT,
      description,
      target_url: claUrl,
    });

    if (existingComment) {
      const body = buildCommentBody({ evaluation, claUrl });
      await upsertBotComment(github, owner, repo, pullNumber, existingComment, body);
    }

    core.info(`CLA check passed for PR #${pullNumber}: ${description}`);
    return { passed: true, evaluation };
  }

  const description =
    evaluation.unsigned.length > 0
      ? `CLA signature required (${evaluation.unsigned.map((u) => `@${u.login}`).join(', ')})`
      : 'Commit author email not linked to a GitHub account';

  await github.rest.repos.createCommitStatus({
    owner,
    repo,
    sha: pr.head.sha,
    state: 'failure',
    context: STATUS_CONTEXT,
    description: description.slice(0, 140),
    target_url: claUrl,
  });

  const body = buildCommentBody({ evaluation, claUrl });
  await upsertBotComment(github, owner, repo, pullNumber, existingComment, body);

  core.info(`CLA check failed for PR #${pullNumber}: ${description}`);
  return { passed: false, evaluation };
}
