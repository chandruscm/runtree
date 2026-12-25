mod common;

use common::*;
use serde_json::Value;
use std::fs;
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

#[test]
fn personal_config_wizard_uses_real_tty_and_matches_scripted_choices() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("sample");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    let script = r#"
import os, pty, select, sys, time, fcntl, termios, struct, json, subprocess, re, base64
from pathlib import Path
binary, state, root, personal = sys.argv[1:]
os.environ.pop('RUNTREE_DAEMON_SOCKET', None)
os.environ.pop('RUNTREE_HOME', None)
os.environ['HOME'] = state
personal = Path(personal)
repo = Path(root) / 'runtree.yaml'
def run(*args):
    return json.loads(subprocess.check_output([binary,'--state-dir',state,'--json',*args],cwd=root))
def drive(args, steps, width=120, height=40, env=None, expected=0, stdout=None):
    pid, fd=pty.fork()
    if pid==0:
        os.chdir(root)
        if stdout is not None:
            os.dup2(stdout.fileno(),1)
        # Capture OSC 52 in this PTY so the test never touches the user's clipboard.
        os.environ['SSH_TTY']='test'
        os.environ.update(TERM='xterm-256color', LC_ALL='C.UTF-8', RUNTREE_ASCII='0', NO_COLOR='')
        os.environ.update(env or {})
        os.execv(binary, [binary,'--state-dir',state]+args)
    def resize(cols):
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack('HHHH',height,cols,0,0))
    resize(width)
    buf=b''
    transcript=b''
    deadline=time.monotonic()+12
    try:
        while True:
            if not select.select([fd],[],[],max(0,deadline-time.monotonic()))[0]:
                raise AssertionError((steps,buf[:180],buf[-160:]))
            try: chunk=os.read(fd,4096)
            except OSError: break
            if not chunk: break
            buf+=chunk
            transcript+=chunk
            if steps and steps[0][0] in buf:
                marker, keys=steps.pop(0)
                buf=b''
                if isinstance(keys, int): resize(keys)
                else: os.write(fd,keys)
        assert not steps,(steps,buf)
        flags=termios.tcgetattr(fd)[3]
        assert flags & termios.ICANON and flags & termios.ECHO,flags
        if b'\x1b[?25l' in transcript:
            assert transcript.rfind(b'\x1b[?25h') > transcript.rfind(b'\x1b[?25l')
        if b'\x1b[?1049h' in transcript:
            assert b'\x1b[?1049l' in transcript and b'\x1b[?1000l' in transcript
        if env and env.get('TERM')=='dumb': assert b'\x1b[' not in transcript,transcript
        if env and env.get('NO_COLOR'): assert not re.search(rb'\x1b\[[\d;]*m', transcript),transcript
    finally:
        os.close(fd)
        _,status=os.waitpid(pid,0)
    assert os.waitstatus_to_exitcode(status)==expected,buf
    return re.sub(rb'\x1b\[[0-9;?]*[a-zA-Z]', b'', transcript)
choose=b'Esc quit'
done=b'Copy a prompt to help your coding agent'
for width in [40,60,80,120,160]:
    screen=drive([],[(choose,b'\x1b')],width).decode()
    assert screen.startswith('◆  Where should runtree'),screen
    assert screen.index('Repository') < screen.index('./runtree.yaml') < screen.index('Personal') < screen.index('Use runtree'),screen
    assert 'runtree.local.yaml' in ''.join(screen.split()),screen
drive(['init'],[(choose,40),(choose,120),(choose,b'\x03')])
drive(['init'],[(b'Resize to',40),(choose,b'\x1b')],18,12)
screen=drive(['init'],[(choose,b'\r'),(b'Ctrl+C quit',b'\x1b'),(choose,b'\x03')],40,12,{'NO_COLOR':'1','LC_ALL':'C'})
assert b'> Repository' in screen and b'Up/Down' in screen and screen.isascii(),screen
screen=drive(['init'],[(b'Choose 1-2',b'2\r'),(b'Esc back',b'\x1b'),(b'Choose 1-2 [2]',b'\x03')],env={'TERM':'dumb'})
assert b'1. Repository' in screen and b'2. Personal' in screen
drive(['init'],[(choose,b'j\r'),(done,b'\x03')])
assert not personal.exists() and not repo.exists()
screen=drive(['init'],[(choose,b'\x1b[B\r'),(done,b'\x1b[B\r')],48).decode()
assert 'Configuration › Personal' in screen and 'Copy setup prompt › No' in screen,screen
assert '● Yes\r\n   ○ No' in screen and '○ Yes\r\n   ● No' in screen,screen
assert not repo.exists() and 'configMode: fallback' in personal.read_text()
drive([],[(b'Which services',b'\x1b'),(b'Personal',b'q')])
before=personal.read_bytes()
screen=drive(['init'],[(choose,b'j\r'),(b'Replace runtree.local.yaml',b'k\r'),(b'Overwrite your personal runtree.local.yaml?',b'\r')])
assert b'Use a coding agent' in screen and b'Check this project for setup issues.' in screen
assert b'Update agent guides' not in screen and b'Set up this machine' not in screen
assert personal.read_bytes()==before
other=personal.with_suffix('.yml')
personal.rename(other)
screen=drive(['init'],[(choose,b'j\r'),(b'Replace runtree.local.yml',b'\x03')])
assert b'Manage your personal runtree.local.yml.' in screen and b'runtree.local.yaml' not in screen
other.rename(personal)
personal.unlink()
repo.write_text('broken: [')
drive(['init'],[(choose,b'j\r'),(b'Use a new personal runtree.local.yaml instead?',b'\r')])
assert not personal.exists() and repo.read_text()=='broken: ['
repo.unlink()
drive(['init'],[(choose,b'\r'),(done,b'\x1b'),(choose,b'\x1b')])
assert not repo.exists()
drive(['init'],[(choose,b'\r'),(done,b'n')])
assert 'Primary runtree' in repo.read_text()
repo.write_text(repo.read_text().replace('./replace-with-your-command','./custom'))
screen=drive(['init'],[(choose,b'\r'),(b'Replace runtree.yaml',b'k\r'),(b"Overwrite this project's runtree.yaml?",b'\r')])
for part in [b'Use a coding agent', b'Set up this worktree', b'Update agent guides', b'./AGENTS.md', b'./.agents/skills/runtree/SKILL.md']:
    assert part in screen,screen
assert './custom' in repo.read_text()
for directory in ['.claude','.cursor']:
    (Path(root)/directory/'skills').mkdir(parents=True)
guides=[(choose,b'\r'),(b'Update agent guides',b'jj\r')]
drive(['init'],guides+[(b'Where should runtree save the agent guides?',b'\x1b'),(b'Update agent guides',b'\x03')])
assert not (Path(root)/'CLAUDE.md').exists()
drive(['init'],guides+[(b'Where should runtree save the agent guides?',b'j\r')])
assert (Path(root)/'.cursor/skills/runtree/SKILL.md').exists()
assert not (Path(root)/'.claude/skills/runtree').exists()
screen=drive(['init'],[(choose,b'\r'),(b'.cursor/skills/runtree/SKILL.md',b'\x03')])
assert b'./AGENTS.md' in screen
mode=b'How should runtree use your personal settings?'
screen=drive(['init'],[(choose,b'j\r'),(mode,b'j\r'),(b'Blank starter',b'j\r'),(done,b'\x1b'),(b'Blank starter',b'\x1b'),(mode,b'\x1b'),(choose,b'\r'),(mode,b'\x03')])
assert '● Blank starter' in screen.decode() and '● Override' in screen.decode()
assert not personal.exists()
screen=drive(['init'],[(choose,b'\r'),(b'Replace runtree.yaml',b'k\r'),(b'Overwrite this project',b'y'),(done,b'\x1b'),(b'Overwrite this project',b'\x1b'),(b'Replace runtree.yaml',b'\r'),(b'Overwrite this project',b'\r')])
assert './custom' in repo.read_text()
drive(['init'],[(choose,b'\r'),(b'Replace runtree.yaml',b'k\r'),(b'Overwrite this project',b'y'),(done,b'\x03')])
assert './custom' in repo.read_text()
screen=drive(['init'],[(choose,b'j\r'),(mode,b'\r'),(done,b'n')])
assert b"Keep using this project's runtree.yaml" in screen and b'Use only your personal runtree.local.yaml' in screen
assert 'configMode: merge' in personal.read_text() and 'services:' not in personal.read_text()
drive([],[(b'Which services',b'\x1b'),(b'Merged',b'q')])
personal.unlink()
screen=drive(['init'],[(choose,b'j\r'),(mode,b'j\r'),(b'Blank starter',b'\r'),(done,b'n')])
assert b"project's current runtree configuration" in screen
assert 'configMode: override' in personal.read_text() and './custom' in personal.read_text()
personal.unlink()
drive(['init'],[(choose,b'j\r'),(mode,b'j\r'),(b'Blank starter',b'j\r'),(done,b'n')])
assert 'configMode: override' in personal.read_text() and './custom' not in personal.read_text()
screen=drive(['init'],[(choose,b'\r'),(b'Use a coding agent',b'\r')])
assert b'currently uses only your personal runtree.local.yaml' in screen
prompt=base64.b64decode(screen.split(b'\x1b]52;c;')[1].split(b'\x07')[0])
assert b'runtree prompt onboard' in prompt and b'using the active settings' in prompt
assert b'explicitly request changes, edit only' in prompt and b'/runtree.yaml`' in prompt
assert b'--state-dir' in prompt and b'./custom' in repo.read_bytes()
personal.write_text(personal.read_text().replace('./replace-with-your-command','sleep 60'))
expected=run('start','app=local','--dry-run')['id']
preview=drive(['start','-i','--json','--dry-run'],[(choose,b'\r\rj\r')])
assert expected.encode() in preview,preview[-500:]
try:
    drive([],[(b'Which services',b'\r\rj\r'),(expected.encode(),b'q')])
    assert [d['id'] for d in run('status','--active','--compact')['deployments']]==[expected]
finally:
    run('stop','--all')

# Exercise the same selection through a preset, a custom copy, and a saved preset.
personal.write_text('''version: 1
configMode: override
project: sample
defaultPreset: dev
presets:
  dev: {app: local}
tasks:
  check: {command: "touch unexpected", confirm: true}
services:
  app:
    environments:
      local: {command: sleep 60}
      review: {command: sleep 60, confirm: true}
''')
expected = run('start','app=local','--dry-run')['id'].encode()
review = run('start','app=review','--dry-run')['id'].encode()
preview=['start','-i','--json','--dry-run']
# The editor uses stderr. Keep stdout independently parseable, including on quit.
import tempfile
for key in [b'\x03',b'\r']:
    with tempfile.TemporaryFile() as output:
        screen=drive(preview+['--compact','app=local'],[(choose,key)],stdout=output)
        output.seek(0)
        raw=output.read()
        assert len(raw.splitlines())==1 and b'\x1b' not in raw,raw
        result=json.loads(raw)
        assert result['ok'] and result['compact']
        if key==b'\x03': assert result['cancelled']
        else: assert result['id'].encode()==expected
screen=drive(preview,[],env={'TERM':'dumb'},expected=2)
assert b'TTY_REQUIRED' in screen and b'service=environment' in screen,screen
screen=drive(['run'],[(choose,b'\r'),(b'Run task check?',b'\x1b'),(choose,b'\r'),(b'Run task check?',b'\x03')])
assert b'Requires confirmation' in screen and b'task:check' in screen,screen
assert not (Path(root)/'unexpected').exists()
screen=drive(preview,[(choose,b'\r\r')])
assert b'dev (default)' in screen and b'Review your selection' in screen and expected in screen,screen
screen=drive(preview+['-p','dev'],[(choose,b'k\rj\rj\r')])
assert b'What would you like to start?' not in screen and review in screen,screen
assert run('start','-p','dev','--dry-run')['id'].encode()==expected
screen=drive(preview,[(choose,b'j\r\r'),(b'Which environment',b'\x1b'),(b'Which services',b'\x1b'),(b'What would',b'\x1b')])
assert b'"cancelled": true' in screen,screen
screen=drive(preview,[(choose,b'\rk\rj\r'),(b'Which services',b'\x1b'),(b'What would',b'\rj\r')])
assert review in screen,screen
for keys, marker in [(b'\r',b'Review your selection'),(b'\rk\r',b'Which environment'),(b'\rs',b'Name:')]:
    screen=drive(['start','-i','--json'],[(choose,keys),(marker,b'\x03')])
    assert b'"cancelled": true' in screen
screen=drive(['start','-i','-p','dev','--json'],[(choose,b'sqa!\r'),(b'Start with a letter',b'\x7f\r'),(b'Saved personal preset',b'\x1b')])
assert run('start','-p','qa','--dry-run')['id'].encode()==expected
live=['start','-i','app=review','--json']
screen=drive(live,[(choose,b'\r'),(b'Start these services?',b'\x03')],env={'RUNTREE_ASCII':'1','NO_COLOR':'1'})
assert b'> Start services' in screen and b'> No' in screen and screen.isascii(),screen
screen=drive(live,[(choose,b'\r'),(b'Start these services?',b'\x1b'),(choose,b'\r'),(b'Start these services?',b'\x03')])
assert b'"cancelled": true' in screen and '› Start services' in screen.decode()
screen=drive(live,[(choose,b'\r'),(b'Start these services?',b'\r')])
assert b'Requires confirmation' in screen and b'"cancelled": true' in screen,screen
assert not run('status','--active','--compact')['deployments']
screen=drive([],[(b'[s] Start',b's'),(b'What would',b'\rk\rj\rj\r'),(b'Start these services?',b'\x1b'),(b'Which services',b'\x03q')])
assert not run('status','--active','--compact')['deployments']
drive([],[(b'[s] Start',b'?'),(b'Controls',b'\x1b[6~\x03q')],40,12)
try:
    screen=drive([],[(b'[s] Start',b's'),(b'What would',b'\r\r'),(b'readiness',b'q')])
    active=run('status','--active','--compact')['deployments']
    assert [d['id'].encode() for d in active]==[expected], (active,screen[-1500:])
    screen=drive([],[(b'[s] Start',b't'),(b'Which task',b'\r'),(b'Run task check?',b'\x1b'),(b'Which task',b'\x03q')])
    assert b'Requires' in screen and b'confirmation:' in screen and b'task:check' in screen,screen
    assert not (Path(root)/'unexpected').exists()
finally:
    run('stop','--all')
try:
    screen=drive(live,[(choose,b'\r'),(b'Start these services?',b'k\r')])
    assert review in screen,screen
    assert [d['id'].encode() for d in run('status','--active','--compact')['deployments']]==[review]
finally:
    run('stop','--all')

# Exercise setup in a main checkout and a linked worktree with an inherited .yml file.
personal.unlink()
repo.unlink()
repo=Path(root)/'runtree.yml'
repo.write_text('''version: 1
project: sample
worktree: {copy: [local.txt]}
services:
  app:
    environments:
      local: {command: sleep 60, envFiles: [.env]}
''')
env=Path(root)/'.env'
(Path(root)/'.env.example').write_text('NAME=sample\n')
setup=[(choose,b'\r'),(b'Set up this worktree',b'j\r')]
drive(['init'],setup+[(b'Create .env from .env.example?',b'\x1b'),(b'Set up this worktree',b'\x03')])
assert not env.exists()
screen=drive(['init'],setup+[(b'Create .env from .env.example?',b'n')])
assert b'Replace runtree.yml' in screen and b'Create .env from an example' in screen
assert not env.exists() and b'Review the values' not in screen
screen=drive(['init'],setup+[(b'Create .env from .env.example?',b'y')])
assert env.read_text()=='NAME=sample\n' and b'Review the values' in screen
assert not run('status','--active','--compact')['deployments']
def git(*args):
    subprocess.check_call(['git','-c','user.name=Test','-c','user.email=test@example.org',*args],cwd=root)
git('commit','--allow-empty','-m','Initial')
linked=Path(root).parent/'branch-例'
git('worktree','add','-b','feature',str(linked))
(Path(root)/'local.txt').write_text('example')
init=['-w',str(linked),'init']
screen=drive(init,[(choose,b'\r'),(b'Create a copy in this worktree',b'\x1b'),(choose,b'\x1b')])
assert b"main checkout's runtree.yml" in screen
assert not (linked/'runtree.yaml').exists()
screen=drive(['-w',str(linked),'init','--agents'],[(b'Update agent guides',b'\r')])
assert (linked/'AGENTS.md').exists() and not (linked/'runtree.yaml').exists(),screen
drive(init,[(choose,b'\r'),(b'Create a copy in this worktree',b'j\r'),(done,b'n')])
assert (linked/'runtree.yaml').exists()
screen=drive(init,[(choose,b'\r'),(b'Bring over required files',b'\x03')])
assert not (linked/'local.txt').exists()
screen=drive(init,setup.copy())
assert (linked/'local.txt').read_text()=='example'
assert b'Review the values' not in screen
screen=drive(init,[(choose,b'\r'),(b'Check this project for setup issues.',b'\x03')])
assert b'Bring over required files' not in screen
"#;
    let info = cli_json(&repo, &state, &["init", "--personal", "--dry-run"], 0);
    let output = Command::new("python3")
        .env("HOME", &state)
        .env_remove("RUNTREE_HOME")
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args(["-c", script, runtree_bin()])
        .arg(&state)
        .arg(&repo)
        .arg(info["path"].as_str().unwrap())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn agent_guide_preview_update_and_doctor_follow_the_existing_skill() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().canonicalize().unwrap().join("例");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    fs::write(repo.join("runtree.yml"), "version: 1\nproject: sample\nservices:\n  app:\n    environments:\n      local: {command: sleep 60}\n").unwrap();
    fs::create_dir_all(repo.join(".opencode/skills")).unwrap();
    fs::create_dir_all(repo.join(".claude/skills")).unwrap();
    let skill = repo.join(".claude/skills/runtree/SKILL.md");
    let instructions = repo.join("CLAUDE.md");
    let run = |args: &[&str]| cli_json(&repo, &state, args, 0);
    let preview = run(&[
        "init",
        "--agents-only",
        "--agent-dir",
        ".claude",
        "--dry-run",
    ]);
    assert_eq!(
        preview["plannedFiles"],
        serde_json::json!([skill, instructions])
    );
    assert!(!skill.exists() && !instructions.exists());
    fs::create_dir_all(skill.parent().unwrap()).unwrap();
    fs::write(&skill, "---\nname: runtree\n---\n\nMy notes").unwrap();
    fs::write(&instructions, "Team instructions").unwrap();
    let updated = run(&["init", "--agents-only"]);
    assert_eq!(updated["writtenFiles"], preview["plannedFiles"]);
    for (path, note) in [(&skill, "My notes"), (&instructions, "Team instructions")] {
        let text = fs::read_to_string(path).unwrap();
        assert!(text.contains(note));
        assert_eq!(text.matches("<!-- runtree:start -->").count(), 1);
    }
    assert_eq!(
        run(&["init", "--agents-only"])["writtenFiles"],
        serde_json::json!([])
    );
    let doctor = run(&["doctor"]);
    assert_eq!(
        doctor["checks"]["agentSkill"]["path"],
        serde_json::json!(skill)
    );
    assert_eq!(doctor["checks"]["agentSkill"]["inSync"], true);
    assert!(!repo.join("AGENTS.md").exists());
    assert!(!repo.join(".agents").exists());
}

#[test]
fn personal_config_resolution_and_agent_handoff() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("Sample App");
    let state = tmp.path().join("state");
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    let run = |args: &[&str], code| cli_json(&repo, &state, args, code);
    let inspect = ["inspect", "config", "--paths"];
    let initial = run(&inspect, 0);
    assert_eq!(initial["activeSources"], serde_json::json!([]));
    let path = Path::new(initial["personal"]["path"].as_str().unwrap());
    assert!(
        path.parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("sample-app-")
    );
    let setup = run(&["prompt", "setup"], 0);
    assert_eq!(setup["configuration"]["personal"], initial["personal"]);
    assert_eq!(
        setup["commands"]["personal"],
        format!(
            "runtree --state-dir '{}' init --personal --json",
            state.display()
        )
    );
    let field = run(
        &["docs", "--schema", "personal", "--field", "configMode"],
        0,
    );
    assert_eq!(
        field["schema"]["enum"],
        serde_json::json!(["fallback", "merge", "override"])
    );
    let schema = run(&["docs", "--schema", "personal"], 0);
    assert!(schema["$defs"]["TaskCheck"].get("required").is_none());
    let strict = run(&["docs", "--schema"], 0);
    assert!(strict["properties"].get("configMode").is_none());
    assert_eq!(
        strict["$defs"]["TaskCheck"]["required"],
        serde_json::json!(["command"])
    );
    let preview = run(&["init", "--personal", "--dry-run"], 0);
    assert_eq!(preview["plannedFiles"], serde_json::json!([path]));
    assert!(!state.exists());
    let init = run(&["init", "--personal"], 0);
    assert_eq!(init["writtenFiles"], preview["plannedFiles"]);
    assert_eq!(init["configMode"], "fallback");
    assert!(
        init["prompt"]
            .as_str()
            .unwrap()
            .contains(path.to_str().unwrap())
    );
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(
        path.parent()
            .unwrap()
            .metadata()
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    assert_eq!(fs::read_dir(&repo).unwrap().count(), 1);
    let starter = fs::read_to_string(path).unwrap();
    assert!(starter.contains("# Your personal runtree settings"));
    assert!(starter.contains("runtree.local.schema.json"));
    assert!(starter.contains(repo.canonicalize().unwrap().to_str().unwrap()));
    assert_eq!(
        run(&["init", "--personal"], 5)["error"]["code"],
        "CONFIG_ALREADY_EXISTS"
    );
    assert_eq!(
        run(&inspect, 0)["activeSources"],
        serde_json::json!(["personal"])
    );
    let file = repo.join("runtree.yaml");
    run(&["init"], 0);
    assert!(
        fs::read_to_string(&file)
            .unwrap()
            .contains("# Primary runtree configuration")
    );
    assert_eq!(
        run(&inspect, 0)["activeSources"],
        serde_json::json!(["repository"])
    );
    let repo_yaml = "version: 1\nproject: original\nnotes: [one, two]\nservices:\n  app:\n    environments:\n      dev: &provider\n        command: run\n        env: { A: base, B: keep }\n      other: *provider\n";
    fs::write(&file, repo_yaml).unwrap();
    fs::write(path, "configMode: fallback\nunknown: ignored").unwrap();
    assert_eq!(
        run(&["inspect", "config"], 0)["config"]["project"],
        "original"
    );
    let merge = run(&["init", "--personal", "--force"], 0);
    assert_eq!(merge["configMode"], "merge");
    let stub = fs::read_to_string(path).unwrap();
    assert_eq!(
        stub.lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect::<Vec<_>>(),
        ["configMode: merge"]
    );
    fs::write(path,format!("{stub}notes: [private-note]\nservices: {{app: {{environments: {{dev: {{env: {{A: personal}}}}}}}}}}\n")).unwrap();
    let merged = run(&["inspect", "config"], 0);
    assert_eq!(
        merged["config"]["notes"],
        serde_json::json!(["private-note"])
    );
    assert_eq!(
        merged["config"]["services"]["app"]["environments"]["dev"]["env"],
        serde_json::json!({"A":"personal","B":"keep"})
    );
    assert_eq!(merged["layers"].as_array().unwrap().len(), 2);
    for kind in ["onboard", "operate"] {
        let response = run(&["prompt", kind], 0);
        assert!(
            response["prompt"]
                .as_str()
                .unwrap()
                .contains(path.to_str().unwrap())
        );
    }
    run(&["init", "--agents-only"], 0);
    assert!(
        !fs::read_to_string(repo.join(".agents/skills/runtree/SKILL.md"))
            .unwrap()
            .contains("private-note")
    );
    let explicit = run(&["inspect", "config", "--config", "runtree.yaml"], 0);
    assert_eq!(
        explicit["config"]["notes"],
        serde_json::json!(["one", "two"])
    );
    assert_eq!(explicit["layers"].as_array().unwrap().len(), 1);
    run(
        &["inspect", "config", "--config", path.to_str().unwrap()],
        2,
    );
    run(&["init", "--personal", "--force", "--from-repo"], 0);
    let copied = fs::read_to_string(path).unwrap();
    assert!(copied.contains("&provider") && copied.contains("configMode: override"));
    assert_eq!(fs::read_to_string(&file).unwrap(), repo_yaml);
    fs::write(&file, "broken: [").unwrap();
    assert_eq!(
        run(&["inspect", "config"], 0)["config"]["project"],
        "original"
    );
    run(&["init", "--personal", "--force", "--from-repo"], 2);
    assert_eq!(fs::read_to_string(path).unwrap(), copied);
    fs::write(path, "configMode: merge\n").unwrap();
    assert_eq!(
        run(&["inspect", "config"], 2)["error"]["code"],
        "CONFIG_PARSE_ERROR"
    );
    fs::write(path, &starter).unwrap();
    assert_eq!(
        run(&["inspect", "config"], 2)["error"]["code"],
        "CONFIG_PARSE_ERROR"
    );
    assert_eq!(run(&inspect, 0)["diagnostic"]["code"], "CONFIG_PARSE_ERROR");
    assert_eq!(
        run(
            &["inspect", "config", "--config", path.to_str().unwrap()],
            0
        )["config"]["project"],
        "sample-app"
    );
    fs::write(path, "configMode: unexpected").unwrap();
    fs::write(&file, repo_yaml).unwrap();
    assert_eq!(
        run(&inspect, 0)["diagnostic"]["details"]["field"],
        "configMode"
    );
    fs::write(path, "broken: [").unwrap();
    assert_eq!(
        run(&["inspect", "config"], 2)["error"]["code"],
        "CONFIG_PARSE_ERROR"
    );
    run(&["inspect", "config", "--config", "runtree.yaml"], 0);
    fs::write(&file, format!("configMode: merge\n{repo_yaml}")).unwrap();
    assert_eq!(
        run(&["inspect", "config", "--config", "runtree.yaml"], 2)["error"]["details"]["field"],
        "configMode"
    );
    fs::remove_file(&file).unwrap();
    fs::write(path, "configMode: merge\n").unwrap();
    run(&["inspect", "config"], 2);
    fs::write(path, format!("configMode: merge\n{repo_yaml}")).unwrap();
    run(&["inspect", "config"], 0);
    fs::rename(path, path.with_extension("yml")).unwrap();
    assert_eq!(
        run(&inspect, 0)["personal"]["path"],
        serde_json::json!(path.with_extension("yml"))
    );
}

#[test]
fn init_actions_preserve_checkout_state_and_quoted_paths() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("main");
    let linked = tmp.path().join("feature's checkout");
    let state = tmp.path().join("user's state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(
        &repo,
        &[
            "-c",
            "user.email=dev@example.com",
            "-c",
            "user.name=Dev",
            "commit",
            "--allow-empty",
            "-m",
            "fixture",
        ],
    );
    run_git(
        &repo,
        &["worktree", "add", "-b", "feature", linked.to_str().unwrap()],
    );
    let repo_yaml =
        "version: 1\nproject: original\nservices: {app: {environments: {local: {command: run}}}}\n";
    fs::write(repo.join("runtree.yaml"), repo_yaml).unwrap();
    let replay = |command: &Value| -> Value {
        let args = command.as_str().unwrap().strip_prefix("runtree ").unwrap();
        let output = Command::new("sh")
            .current_dir(&repo)
            .env_remove("RUNTREE_DAEMON_SOCKET")
            .env("RUNTREE_HOME", tmp.path().join("other-state"))
            .env("HOME", tmp.path().join("other-state"))
            .arg("-c")
            .arg(format!(r#""$0" {args}"#))
            .arg(runtree_bin())
            .output()
            .unwrap();
        assert!(output.status.success(), "{args}: {output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let preview = cli_json(
        &repo,
        &state,
        &["-w", "feature", "init", "--force", "--dry-run"],
        0,
    );
    assert!(!linked.join("runtree.yaml").exists());
    let written = replay(&preview["nextActions"][0]);
    assert_eq!(written["writtenFiles"], preview["plannedFiles"]);
    assert!(linked.join("runtree.yaml").exists());
    assert_eq!(
        fs::read_to_string(repo.join("runtree.yaml")).unwrap(),
        repo_yaml
    );
    let setup = cli_json(&repo, &state, &["-w", "feature", "prompt", "setup"], 0);
    let personal = replay(&setup["commands"]["personal"]);
    assert_eq!(personal["worktreePath"], preview["worktreePath"]);
    assert_eq!(personal["path"], setup["configuration"]["personal"]["path"]);
    assert_eq!(
        replay(&personal["nextActions"][0])["personal"]["active"],
        true
    );
    let config = "dev's config.yaml";
    fs::write(
        repo.join(config),
        repo_yaml.replace("command: run", "command: sleep 50"),
    )
    .unwrap();
    for kind in ["setup", "onboard", "operate"] {
        let response = cli_json(
            &repo,
            &state,
            &["-w", "feature", "--config", config, "prompt", kind],
            0,
        );
        let prompt = response["prompt"].as_str().unwrap();
        let prefix = prompt.split('`').nth(1).unwrap();
        let inspected = replay(&serde_json::json!(format!(
            "{prefix} inspect config --paths --json"
        )));
        assert_eq!(
            inspected["explicit"],
            serde_json::json!(repo.canonicalize().unwrap().join(config))
        );
        assert_eq!(inspected["worktreePath"], preview["worktreePath"]);
        assert_eq!(inspected["personal"]["path"], personal["path"]);
        assert!(inspected.get("diagnostic").is_none());
    }
    let dry = cli_json(
        &repo,
        &state,
        &[
            "-w",
            "feature",
            "--config",
            config,
            "start",
            "app=local",
            "--no-external-reuse",
            "--no-setup",
            "--dry-run",
        ],
        0,
    );
    let launch = &dry["nextActions"][0];
    assert!(launch.as_str().unwrap().contains("--no-external-reuse"));
    let started = replay(launch);
    assert_eq!(started["id"], dry["id"]);
    assert_eq!(
        replay(&started["nextActions"][1])["deployments"][0]["id"],
        dry["id"]
    );
    cli_json(
        &repo,
        &state,
        &["stop", "--id", started["id"].as_str().unwrap()],
        0,
    );

    // A personal file placed by hand in a sibling must never grant trust.
    let inside = linked.join("state");
    let file = personal_file(&repo, &inside);
    fs::write(file, "configMode: merge\nopen: {trustedSchemes: [custom]}").unwrap();
    let inspected = cli_json(&repo, &inside, &["inspect", "config"], 0);
    let warnings_str = inspected["userConfigWarnings"].to_string();
    assert!(
        warnings_str.contains("Ignored `open` settings") && warnings_str.contains("URI schemes"),
        "expected in-tree open stripping warning: {warnings_str}"
    );
    assert!(
        !inspected["config"]["open"]["trustedSchemes"]
            .to_string()
            .contains("custom")
    );
    assert_eq!(
        cli_json(&repo, &inside, &["init", "--personal", "--force"], 2)["error"]["code"],
        "INSECURE_PATH"
    );
}

#[test]
fn config_inspection_and_doctor_agree_on_invalid_sources() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir(&repo).unwrap();
    cli_json(&repo, &state, &["init"], 0);
    let personal = personal_file(&repo, &state);
    fs::write(&personal, "configMode: override\nservices: {}").unwrap();
    let explicit = repo.join("invalid.yaml");
    fs::write(&explicit, "broken: [").unwrap();
    for (flags, path, source) in [
        (
            vec!["--config", explicit.to_str().unwrap()],
            &explicit,
            "explicit",
        ),
        (vec![], &personal, "personal"),
    ] {
        let doctor = cli_json(&repo, &state, &[&flags[..], &["doctor"]].concat(), 1);
        let config = &doctor["checks"]["config"];
        assert_eq!(config["path"], serde_json::json!(path));
        assert_eq!(
            config["sources"]["activeSources"],
            serde_json::json!([source])
        );
        let output = state_command(&state)
            .current_dir(&repo)
            .args(&flags)
            .args(["doctor", "--text"])
            .output()
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        assert_eq!(
            text.matches(config["error"].as_str().unwrap()).count(),
            1,
            "{text}"
        );
        for args in [
            ["inspect", "config", "--paths", "--compact"],
            ["inspect", "--compact", "config", "--paths"],
        ] {
            let output = state_command(&state)
                .current_dir(&repo)
                .args(&flags)
                .args(args)
                .arg("--json")
                .output()
                .unwrap();
            assert!(output.status.success());
            assert_eq!(String::from_utf8_lossy(&output.stdout).lines().count(), 1);
            let report: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(report["compact"], true);
            assert_eq!(report["diagnostic"], config["diagnostic"]);
            assert_eq!(report["activeSources"], config["sources"]["activeSources"]);
        }
    }
}

#[test]
fn explicit_config_excludes_personal_presets_and_legacy_settings() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir(&repo).unwrap();
    let run = |args: &[&str], code| cli_json(&repo, &state, args, code);
    run(&["init"], 0);
    let yaml = fs::read_to_string(repo.join("runtree.yaml")).unwrap();
    let personal = personal_file(&repo, &state);
    let presets = personal.parent().unwrap().join("presets");
    fs::create_dir(&presets).unwrap();
    fs::write(presets.join("mine.json"), r#"{"app":"local"}"#).unwrap();
    let hash =
        runtree_core::worktree_state::fnv1a64_hex(&repo.canonicalize().unwrap().to_string_lossy());
    let old = state.join("projects").join(hash);
    fs::create_dir(&old).unwrap();
    fs::write(
        old.join("config.yaml"),
        "runtime: {allowExternalReuse: false}",
    )
    .unwrap();
    fs::write(state.join("config.yml"), "broken: [").unwrap();
    fs::write(repo.join("runtree.local.yaml"), "broken: [").unwrap();
    let automatic = run(&["inspect", "config"], 0);
    assert_eq!(automatic["config"]["presets"]["mine"]["app"], "local");
    // Legacy migration warnings were removed; stray legacy paths are ignored silently.
    assert!(
        automatic.get("userConfigWarnings").is_none(),
        "unexpected userConfigWarnings: {automatic}"
    );
    let paths_report = run(&["inspect", "config", "--paths"], 0);
    assert!(
        paths_report.get("userConfigWarnings").is_none(),
        "unexpected userConfigWarnings in --paths: {paths_report}"
    );
    fs::write(&personal, format!("configMode: merge\n{yaml}")).unwrap();
    for file in ["runtree.yaml", personal.to_str().unwrap()] {
        let explicit = run(&["inspect", "config", "--config", file], 0);
        assert!(explicit["config"]["presets"]["mine"].is_null());
        assert!(explicit.get("userConfigWarnings").is_none());
    }
    for mode in ["typo", "{merge: null}"] {
        fs::write(&personal, format!("configMode: {mode}\n{yaml}")).unwrap();
        let error = run(
            &["inspect", "config", "--config", personal.to_str().unwrap()],
            2,
        );
        assert_eq!(error["error"]["details"]["field"], "configMode");
    }
    run(&["inspect", "config", "--config", "runtree.yaml"], 0);
}

#[test]
fn personal_config_copies_never_elevate_repo_grants_or_follow_symlinks() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir(&repo).unwrap();
    let state = tmp.path().join("state");
    let run = |args: &[&str], exit| cli_json(&repo, &state, args, exit);
    for inside in [&repo, &repo.join("state")] {
        let err = cli_json(&repo, inside, &["init", "--personal"], 2);
        assert_eq!(err["error"]["code"], "INSECURE_PATH");
        assert!(!inside.join("projects").exists());
    }
    let unresolved = tmp.path().join("missing/../repo/state");
    for args in [
        vec!["init", "--personal", "--dry-run"],
        vec!["init", "--personal"],
    ] {
        assert_eq!(
            cli_json(&repo, &unresolved, &args, 2)["error"]["code"],
            "INSECURE_PATH"
        );
        assert!(!tmp.path().join("missing").exists());
        assert!(!repo.join("state").exists());
    }
    // `open:` is forbidden in repository `runtree.yaml` so repo grants can never be elevated.
    let bad_repo_yaml = "version: 1\nproject: test\nopen: { trustedSchemes: [custom] }\nservices: {app: {environments: {local: {command: run}}}}\n";
    fs::write(repo.join("runtree.yaml"), bad_repo_yaml).unwrap();
    let repo_err = run(&["init", "--personal", "--from-repo"], 2);
    assert_eq!(repo_err["error"]["code"], "CONFIG_INVALID");
    assert_eq!(repo_err["error"]["details"]["field"], "open");

    let yaml =
        "version: 1\nproject: test\nservices: {app: {environments: {local: {command: run}}}}\n";
    fs::write(repo.join("runtree.yaml"), yaml).unwrap();
    let result = run(&["init", "--personal", "--from-repo"], 0);
    let file = Path::new(result["path"].as_str().unwrap());
    assert!(!fs::read_to_string(file).unwrap().contains("trustedSchemes"));
    fs::remove_file(file).unwrap();
    std::os::unix::fs::symlink(repo.join("runtree.yaml"), file).unwrap();
    assert_eq!(
        run(&["init", "--personal", "--force"], 2)["error"]["code"],
        "INSECURE_PATH"
    );
    assert_eq!(
        run(&["inspect", "config"], 2)["error"]["code"],
        "INSECURE_PATH"
    );
    run(&["inspect", "config", "--config", "runtree.yaml"], 0);
    assert_eq!(fs::read_to_string(repo.join("runtree.yaml")).unwrap(), yaml);
}

#[test]
fn personal_config_is_shared_between_linked_worktrees_but_runs_in_each_checkout() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("sample/main");
    let other = tmp.path().join("another/sample/main");
    let linked = tmp.path().join("sample/feature");
    for path in [&repo, &other] {
        fs::create_dir_all(path).unwrap();
        run_git(path, &["init", "-b", "main"]);
    }
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);
    run_git(&repo, &["commit", "--allow-empty", "-m", "fixture"]);
    run_git(&repo, &["worktree", "add", "-b", "feature", "../feature"]);
    let inspect = ["inspect", "config", "--paths"];
    let start = cli_json(&linked, &state, &["init", "--personal"], 0);
    let path = Path::new(start["path"].as_str().unwrap());
    assert_eq!(
        cli_json(&repo, &state, &inspect, 0)["personal"]["path"],
        start["path"]
    );
    assert_ne!(
        cli_json(&other, &state, &inspect, 0)["personal"]["path"],
        start["path"]
    );
    let yaml = "version: 1\nproject: personal\nservices:\n  app:\n    environments:\n      local:\n        command: sleep 60\n        envFiles: [.env]\n        ready: {command: 'test -f .env'}\n        verify: {cwd: {command: 'test \"$WHERE\" = \"$(cat location)\"'}}\n";
    fs::write(path, yaml).unwrap();
    let mut ids = vec![];
    for (checkout, label) in [(&repo, "first"), (&linked, "second")] {
        fs::write(checkout.join(".env"), format!("WHERE={label}\n")).unwrap();
        fs::write(checkout.join("location"), label).unwrap();
        fs::create_dir(checkout.join("nested")).unwrap();
        let run = |args: &[&str]| cli_json(&checkout.join("nested"), &state, args, 0);
        let preview = run(&["start", "app=local", "--dry-run"]);
        assert_eq!(preview["services"]["app"]["env"]["WHERE"], label);
        let live = run(&["start", "app=local"]);
        assert_eq!(live["id"], preview["id"]);
        let id = live["id"].as_str().unwrap();
        run(&["verify", "--id", id]);
        ids.push(id.to_string());
        assert!(!checkout.join("runtree.yaml").exists());
    }
    assert_ne!(ids[0], ids[1]);
    let status = cli_json(&repo, &state, &["status", "--active", "--compact"], 0);
    assert_eq!(status["deployments"].as_array().unwrap().len(), 2);
    for id in ids {
        cli_json(&repo, &state, &["stop", "--id", &id], 0);
    }
    fs::write(repo.join("runtree.yaml"), yaml.replace("personal", "repo")).unwrap();
    let inherited = cli_json(&linked, &state, &inspect, 0);
    assert_eq!(inherited["repository"]["inherited"], true);
    assert_eq!(inherited["personal"]["active"], false);
    cli_json(&linked, &state, &["init", "--from-repo"], 0);
    assert!(linked.join("runtree.yaml").is_file());
    assert_eq!(
        cli_json(&linked, &state, &inspect, 0)["repository"]["inherited"],
        false
    );
}

#[test]
fn configuration_issues_locate_keys_and_precede_any_application_work() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    let state = root.join("state");
    let file = root.join("runtree.yaml");
    let base = r#"version: 1
project: sample
services:
  app:
    environments:
      local:
        command: touch launched
        envCommand: touch fetched
        prepare: [build]
tasks:
  build: {command: touch prepared}
"#;
    fs::write(&file, base).unwrap();
    let overlay = personal_file(root, &state);
    fs::write(
        &overlay,
        r#"routing:
  mode: direct
  protocol: https
services:
  app:
    environments:
      local:
        ready: {http: https://example.test, timout: canary}
        envFiles: [file, {path: other, reqired: canary}]
        scope: canary
        route: {appPort: canary}
        dir: "{{ worktree.path }}/canary"
tasks:
  build:
    check: {command: probe, shell: [canary]}
configMode: merge
"#,
    )
    .unwrap();
    for args in [
        vec!["explain", "app=local"],
        vec!["start", "app=local", "--dry-run"],
        vec!["start", "app=local"],
    ] {
        let output = cli_json(root, &state, &args, 2);
        assert!(!output.to_string().contains("canary"));
        let err = &output["error"];
        assert_eq!(err["code"], "CONFIG_UNKNOWN_FIELD", "{err}");
        let details = &err["details"];
        assert_eq!(details["path"], "routing.protocol");
        assert_eq!(details["definition"], "RoutingGlobalConfig");
        assert_eq!(details["suggestions"][0], "routing.https");
        assert_eq!(details["line"], 3, "{details}");
        assert_eq!(details["column"], 3);
        assert!(
            details["file"]
                .as_str()
                .unwrap()
                .ends_with("runtree.local.yaml")
        );
        let issues = details["issues"].as_array().unwrap();
        assert_eq!(issues.len(), 7);
        assert_eq!(
            issues[1]["suggestions"][0],
            "services.app.environments.local.ready.timeout"
        );
        assert_eq!(issues[2]["line"], 9);
        assert_eq!(
            issues[2]["path"],
            "services.app.environments.local.envFiles[1].reqired"
        );
        assert!(issues[3]["available"].to_string().contains("worktree"));
        assert_eq!(issues[4]["actual"], "string");
        assert_eq!(issues[5]["code"], "TEMPLATE_NOT_SUPPORTED");
        assert!(issues[6]["hint"].as_str().unwrap().contains("one string"));
    }
    let full = cli_json(root, &state, &["doctor"], 1);
    let compact = cli_json(root, &state, &["doctor", "--compact"], 1);
    for diagnostic in [
        &full["checks"]["config"]["diagnostic"],
        &compact["failures"][0],
    ] {
        assert_eq!(diagnostic["code"], "CONFIG_UNKNOWN_FIELD");
        assert_eq!(diagnostic["details"]["issues"].as_array().unwrap().len(), 7);
        assert!(!diagnostic.to_string().contains("canary"));
    }
    for name in ["prepared", "fetched", "launched"] {
        assert!(!root.join(name).exists());
    }
    fs::write(
        &overlay,
        "tasks:\n  build:\n    check: {skipOn: [0]}\nconfigMode: merge\n",
    )
    .unwrap();
    let err = cli_json(root, &state, &["explain", "app=local"], 2);
    assert_eq!(
        err["error"]["details"]["path"], "tasks.build.check.command",
        "{err}"
    );
    assert_eq!(err["error"]["details"]["line"], 3);
    fs::remove_file(overlay).unwrap();
    fs::write(
        &file,
        format!("{base}routing:\n  <<: [ &a {{protocol: https}}, {{https: false}} ]\n"),
    )
    .unwrap();
    let err = cli_json(root, &state, &["explain", "app=local"], 2);
    assert_eq!(err["error"]["details"]["line"], 13, "{err}");
    assert_eq!(err["error"]["details"]["column"], 13);
}

#[test]
fn offline_validation_distinguishes_impossible_exports_from_selection_and_runtime_values() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let base = r#"version: 1
project: sample
services:
  app:
    environments:
      local:
        command: ./serve
        envCommand: touch fetched
        env: {API: "{{ services.api.exports.settings.url }}"}
  api:
    environments:
      full: {exports: {settings: {url: "https://api.example.test"}}}
      limited: {exports: {settings: {other: true}}}
      computed: {exports: {settings: {"{{ env.NAME }}": value}}}
"#;
    let write = |yaml: &str| fs::write(repo.join("runtree.yaml"), yaml).unwrap();
    write(base);
    for pair in ["api=full", "api=computed"] {
        cli_json(repo, &state, &["explain", "app=local", pair], 0);
    }
    let err = cli_json(repo, &state, &["start", "app=local", "api=limited"], 2);
    assert_eq!(err["error"]["code"], "SERVICE_PROPERTY_UNAVAILABLE");
    assert_eq!(err["error"]["details"]["available"][0], "settings");
    assert!(!repo.join("fetched").exists());
    for (from, to, code, field) in [
        (
            "api.exports",
            "absent.exports",
            "SERVICE_NOT_FOUND",
            "env.API",
        ),
        (
            "exports.settings.url",
            "exports.typo",
            "SERVICE_PROPERTY_UNAVAILABLE",
            "env.API",
        ),
        (
            "command: ./serve",
            "command: ./serve\n        url: https://bad.test",
            "CONFIG_INVALID",
            "url",
        ),
        (
            "command: ./serve",
            "command: ./serve\n        ready: {command: probe, bodyContains: canary}",
            "CONFIG_INVALID",
            "ready.bodyContains",
        ),
        (
            "command: ./serve",
            "command: ./serve\n        ready: {command: probe, timeout: canary}",
            "CONFIG_INVALID",
            "ready.timeout",
        ),
        (
            "command: ./serve",
            "command: ./serve\n        health: {tcp: 'a:1', shell: canary}",
            "CONFIG_INVALID",
            "health.shell",
        ),
        (
            "command: ./serve",
            "command: ./serve\n        verify: {ping: {command: probe, headers: {X: canary}}}",
            "CONFIG_INVALID",
            "verify.ping.headers",
        ),
        (
            "command: ./serve",
            "command: ./serve\n        splits: [{name: a, run: true}, {name: b, run: true}]",
            "CONFIG_INVALID",
            "splits",
        ),
    ] {
        write(&base.replace(from, to));
        // Even when only api is selected, the declaration itself is invalid.
        let err = cli_json(repo, &state, &["explain", "api=full"], 2);
        assert_eq!(err["error"]["code"], code, "{err}");
        assert_eq!(
            err["error"]["details"]["path"],
            format!("services.app.environments.local.{field}")
        );
        assert!(err["error"]["details"]["line"].is_number());
        assert!(!err.to_string().contains("canary"));
    }
}

#[test]
fn template_errors_identify_the_destination_without_echoing_input() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    for (spec, field, code) in [
        (
            "dir: '{{ worktree.path }}/canary'\n        command: sleep 5",
            "dir",
            "TEMPLATE_NOT_SUPPORTED",
        ),
        (
            "url: 'https://canary/{{ env.API }}'",
            "url",
            "TEMPLATE_CONTEXT_UNAVAILABLE",
        ),
        (
            "command: sleep 5\n        env: {X: 'canary{{ services.app.exports.absent }}'}",
            "env.X",
            "SERVICE_PROPERTY_UNAVAILABLE",
        ),
    ] {
        fs::write(tmp.path().join("runtree.yaml"), format!(
            "version: 1\nproject: diagnostics\nservices:\n  app:\n    environments:\n      dev:\n        {spec}\n"
        )).unwrap();
        let res = cli_json(tmp.path(), &state, &["start", "app=dev", "--dry-run"], 2);
        assert_eq!(res["error"]["code"], code, "{res}");
        assert_eq!(
            res["error"]["details"]["field"],
            format!("services.app.environments.dev.{field}")
        );
        assert!(!res.to_string().contains("canary"));
    }
}

#[test]
fn closing_schema_output_early_does_not_panic() {
    use std::process::Stdio;
    let tmp = TempDir::new().unwrap();
    let mut child = runtree_cmd(&tmp.path().join("test-home"))
        .current_dir(tmp.path())
        .arg("--state-dir")
        .arg(tmp.path().join("state"))
        .args(["docs", "--schema"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(result.stderr.is_empty());
}

#[test]
fn legacy_configuration_reports_migration_without_writing() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    fs::write(root.join("runtree.jsonc"), "// old\n{}").unwrap();
    for args in [&["init", "--yes"][..], &["explain", "app=local"]] {
        let err = cli_json(root, &state, args, 2);
        assert_eq!(err["error"]["code"], "UNSUPPORTED_CONFIG_FORMAT");
        assert!(
            err["error"]["hint"]
                .as_str()
                .unwrap()
                .contains("runtree.yaml")
        );
    }
    assert!(!root.join("runtree.yaml").exists());
    fs::write(
        root.join("runtree.yml"),
        "version: 1\nproject: demo\nservices: {app: {environments: {local: {command: run}}}}\n",
    )
    .unwrap();
    cli_json(root, &state, &["explain", "app=local"], 0);
    fs::create_dir_all(&state).unwrap();
    fs::write(
        state.join("config.json"),
        r#"{"runtime":{"allowExternalReuse":false}}"#,
    )
    .unwrap();
    cli_json(root, &state, &["explain", "app=local"], 0);
}

#[test]
fn yaml_errors_locate_commands_without_exposing_source() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let path = root.join("runtree.yaml");
    for (yaml, hint) in [
        ("version: 1\ncommand: tool 'canary ? 0 : 1'\n", "command: |"),
        ("canary: 1\ncanary: 2", "each key once"),
        ("x: *canary", "&name"),
        ("<<: canary", "mapping or sequence"),
        ("x: 'canary", "unfinished"),
        ("x: canary\n  y: 1", "indentation"),
    ] {
        fs::write(&path, yaml).unwrap();
        let out = cli_json(root, &state, &["explain", "app=local"], 2);
        let error = &out["error"];
        assert_eq!(error["code"], "CONFIG_PARSE_ERROR");
        assert_eq!(
            error["details"]["path"],
            path.canonicalize().unwrap().to_str().unwrap()
        );
        assert!(error["hint"].as_str().unwrap().contains(hint), "{out}");
        assert!(!out.to_string().contains("canary"));
        if hint == "command: |" {
            assert_eq!(error["details"]["line"], 2);
            assert_eq!(error["details"]["column"], 27);
        }
    }
}

#[test]
fn cli_docs_schema_completion_and_dry_run_contracts() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    let proxy_port = free_port();
    fs::write(
        repo.join(".env"),
        "APP_SECRET=my_super_secret_123\nJWT_TOKEN_EXPIRES_IN=30d\nAWS_S3_ACCESS_KEY_ID=\n",
    )
    .unwrap();
    fs::create_dir_all(repo.join("apps/web")).unwrap();
    fs::write(
        repo.join("apps/web/package.json"),
        r#"{"name":"web","scripts":{"dev":"vite"}}"#,
    )
    .unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: testproj
routing:
  enabled: true
  https: false
  tld: localhost
  port: {proxy_port}
services:
  api:
    environments:
      local:
        envFiles: [".env", ".env.optional.missing"]
        secrets: [MY_TOKEN, APP_SECRET, AWS_S3_ACCESS_KEY_ID]
        command: "sleep 30"
        route:
          subdomain: api
        env:
          MY_TOKEN: "tok_abc123456"
      staging:
        confirm: true
        secrets: [MY_TOKEN]
        command: "sleep 30"
        route:
          subdomain: api
        env:
          MY_TOKEN: "tok_abc123456"
  web:
    environments:
      local:
        envFiles: [".env", ".env.optional.missing"]
        secrets: [APP_SECRET, AWS_S3_ACCESS_KEY_ID]
        dir: apps/web
        command: "pnpm run dev"
        route: true
tasks:
  migrate:
    command: "echo MIGRATE_OK"
presets:
  local:
    api: local
    web: local
  staging:
    api: staging
defaultPreset: local
"#
        ),
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    let sock = tmp.path().join("daemon.sock");

    // 0. Grouped root --help (no `ui`, clean 4 sections)
    let help_out = runtree_cmd(&tmp.path().join("test-home"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(help_out.status.success());
    let help_txt = String::from_utf8_lossy(&help_out.stdout);
    assert!(
        help_txt
            .split("Core Workflow:")
            .next()
            .unwrap()
            .contains("runtree prompt setup --copy")
    );
    assert!(help_txt.contains("Core Workflow:"));
    assert!(help_txt.contains("Interactive & Inspection:"));
    assert!(help_txt.contains("Setup & Worktrees:"));
    assert!(help_txt.contains("System & Agents:"));
    assert!(!help_txt.contains("\n  ui "));

    // 1. docs, docs --schema, and hidden backward-compatible `schema`
    let docs_out = runtree_cmd(&tmp.path().join("test-home"))
        .arg("docs")
        .output()
        .unwrap();
    assert!(docs_out.status.success());
    let docs_txt = String::from_utf8_lossy(&docs_out.stdout);
    for obsolete in [
        "changeOrigin:",
        "postCreate",
        "last hydration",
        "scope: shared",
        "--section recipes",
    ] {
        assert!(!docs_txt.contains(obsolete), "{obsolete}");
    }
    assert!(runtree_core::docs::render_doc_section("recipes").is_none());

    let schema_flag_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["docs", "--schema"])
        .output()
        .unwrap();
    assert!(schema_flag_out.status.success());
    let schema_json: Value = serde_json::from_slice(&schema_flag_out.stdout).unwrap();
    assert!(schema_json.to_string().contains("routing"));

    let schema_alias_out = runtree_cmd(&tmp.path().join("test-home"))
        .arg("schema")
        .output()
        .unwrap();
    assert!(schema_alias_out.status.success());
    assert_eq!(schema_flag_out.stdout, schema_alias_out.stdout);

    // 1b. Aliases (`ps`, `up`, `worktree`) and `daemon tls status`
    let ps_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["ps", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(ps_out.status.success());
    let wt_alias_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["worktree", "list", "--json"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(wt_alias_out.status.success());
    let tls_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["daemon", "tls", "status", "--json"])
        .output()
        .unwrap();
    assert!(tls_out.status.success());

    // 2. completion
    let comp_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["completion", "zsh"])
        .output()
        .unwrap();
    assert!(comp_out.status.success());

    // 3. doctor --json
    let doc_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["doctor", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(
        doc_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&doc_out.stderr)
    );
    let doc_json: Value = serde_json::from_slice(&doc_out.stdout).unwrap();
    assert_eq!(doc_json["ok"], true);
    assert_eq!(doc_json["healthy"], true);
    assert_eq!(doc_json["zeroExternalDependencies"], true);

    // 4. dry-run via `up` alias -> exit 0, secrets redacted cleanly (empty & _EXPIRES_IN preserved),
    // manifest scripts do not change the command, and missingEnvFiles are surfaced.
    let dry_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["up", "-p", "local", "--dry-run", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert_eq!(dry_out.status.code(), Some(0));
    let dry_txt = String::from_utf8_lossy(&dry_out.stdout);
    assert!(dry_txt.contains("***REDACTED***"));
    assert!(!dry_txt.contains("my_super_secret_123"));
    assert!(!dry_txt.contains("tok_abc123456"));
    let dry_json: Value = serde_json::from_slice(&dry_out.stdout).unwrap();
    let web_svc = &dry_json["services"]["web"];
    assert!(web_svc.get("frameworkDetected").is_none());
    assert_eq!(
        web_svc["missingEnvFiles"],
        serde_json::json!([".env.optional.missing"])
    );
    assert_eq!(web_svc["effectiveCommand"], "pnpm run dev");
    assert_eq!(web_svc["env"]["JWT_TOKEN_EXPIRES_IN"], "30d");
    assert_eq!(web_svc["env"]["AWS_S3_ACCESS_KEY_ID"], "");

    // 4b. doctor detects genuine port_in_use conflict and reports healthy: false
    let occupied = TcpListener::bind(("127.0.0.1", proxy_port)).unwrap();
    let doc_conflict = runtree_cmd(&tmp.path().join("test-home"))
        .args(["doctor", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(!doc_conflict.status.success());
    let doc_conflict_json: Value = serde_json::from_slice(&doc_conflict.stdout).unwrap();
    assert_eq!(doc_conflict_json["healthy"], false);
    assert_eq!(
        doc_conflict_json["checks"]["routingProxy"]["status"],
        "port_in_use"
    );
    drop(occupied);

    // 5. staging confirm guard -> exit 4
    let stg_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["start", "--preset", "staging", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert_eq!(stg_out.status.code(), Some(4));

    // 6. run one-shot task
    let task_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["run", "migrate", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(task_out.status.success());
    let task_json: Value = serde_json::from_slice(&task_out.stdout).unwrap();
    assert!(task_json["output"].as_str().unwrap().contains("MIGRATE_OK"));

    // 7. init --agents --dry-run plans YAML + SKILL.md + AGENTS.md
    let fresh = tmp.path().join("fresh-init");
    fs::create_dir_all(&fresh).unwrap();
    run_git(&fresh, &["init", "-b", "main"]);
    run_git(&fresh, &["config", "user.email", "dev@example.com"]);
    run_git(&fresh, &["config", "user.name", "Dev"]);
    fs::write(fresh.join("README.md"), "# fresh\n").unwrap();
    run_git(&fresh, &["add", "."]);
    run_git(&fresh, &["commit", "-m", "init"]);
    fs::create_dir_all(fresh.join("apps/client/node_modules")).unwrap();
    fs::write(fresh.join("apps/client/.env"), "SECRET=never-emit-this").unwrap();
    fs::write(fresh.join("pnpm-lock.yaml"), "").unwrap();

    let init_dry = runtree_cmd(&tmp.path().join("test-home"))
        .args(["init", "--agents", "--dry-run", "--yes", "--json"])
        .current_dir(&fresh)
        .output()
        .unwrap();
    assert_eq!(init_dry.status.code(), Some(0));
    let init_dry_txt = String::from_utf8_lossy(&init_dry.stdout);
    let preview: Value = serde_json::from_str(&init_dry_txt).unwrap();
    assert_eq!(preview["editableTemplate"], true);
    assert_eq!(preview["services"], serde_json::json!(["app"]));
    assert!(preview.get("discovery").is_none());
    assert!(!init_dry_txt.contains("never-emit-this"));
    assert!(init_dry_txt.contains("runtree.yaml"));
    assert!(!init_dry_txt.contains("--format"));
    assert!(init_dry_txt.contains(".agents/skills/runtree/SKILL.md"));
    assert!(init_dry_txt.contains("AGENTS.md"));
    assert!(!fresh.join("runtree.yaml").exists());

    // 8a. Default `init --yes --json` creates ONLY `runtree.yaml` (strict single-file default: no .gitignore, no agent docs)
    let init_default = runtree_cmd(&tmp.path().join("test-home"))
        .args(["init", "--yes", "--json"])
        .current_dir(&fresh)
        .output()
        .unwrap();
    assert!(init_default.status.success());
    let starter = fs::read_to_string(fresh.join("runtree.yaml")).unwrap();
    for key in [
        "presets:",
        "defaultPreset:",
        "pnpm",
        "envFiles:",
        "worktree:",
    ] {
        assert!(!starter.contains(key), "{starter}");
    }
    assert!(
        !fresh.join(".gitignore").exists(),
        "default init must NOT modify or create .gitignore"
    );
    assert!(
        !fresh.join(".agents/skills/runtree/SKILL.md").exists(),
        "default init must NOT create agent docs without --agents"
    );
    assert!(
        !fresh.join("AGENTS.md").exists(),
        "default init must NOT create AGENTS.md without --agents"
    );

    // 8b. Explicit `--agents --force` creates SKILL.md and AGENTS.md
    let init_real = runtree_cmd(&tmp.path().join("test-home"))
        .args(["init", "--yes", "--agents", "--force", "--json"])
        .current_dir(&fresh)
        .output()
        .unwrap();
    assert!(init_real.status.success());
    assert!(fresh.join("runtree.yaml").is_file());
    assert!(fresh.join(".agents/skills/runtree/SKILL.md").is_file());
    assert!(fresh.join("AGENTS.md").is_file());
    assert!(!fresh.join(".gitignore").exists());

    // 9. init --agents-only --yes succeeds without overwriting runtree.yaml
    let agents_only = runtree_cmd(&tmp.path().join("test-home"))
        .args(["init", "--agents-only", "--yes", "--json"])
        .current_dir(&fresh)
        .output()
        .unwrap();
    assert!(agents_only.status.success());
}

#[test]
fn docs_schema_list_per_def_and_compact_lookup() {
    let tmp = TempDir::new().unwrap();
    let full = runtree_cmd(&tmp.path().join("test-home"))
        .args(["docs", "--schema"])
        .output()
        .unwrap();
    assert!(full.status.success());

    let list_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["docs", "--schema", "list"])
        .output()
        .unwrap();
    assert!(list_out.status.success());
    let list_json: Value = serde_json::from_slice(&list_out.stdout).unwrap();
    let defs = list_json["definitions"].as_array().unwrap();
    assert!(defs.iter().any(|d| d == "ServiceConfig"));
    assert!(defs.iter().any(|d| d == "ServiceRouteObject"));

    let compact_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["docs", "--schema", "ServiceRouteObject", "--compact"])
        .output()
        .unwrap();
    assert!(compact_out.status.success());
    let compact_str = String::from_utf8_lossy(&compact_out.stdout);
    assert!(
        compact_str.lines().count() == 1,
        "compact JSON should be single-line: {compact_str}"
    );
    assert!(
        compact_str.len() < full.stdout.len() / 4,
        "per-def compact schema ({} bytes) should be much smaller than full schema ({} bytes)",
        compact_str.len(),
        full.stdout.len()
    );
    let compact_json: Value = serde_json::from_str(compact_str.trim()).unwrap();
    assert_eq!(compact_json["definition"], "ServiceRouteObject");
    assert!(compact_json["schema"]["properties"]["link"].is_object());

    let missing_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["docs", "--schema", "NoSuchDef", "--json"])
        .output()
        .unwrap();
    assert_eq!(missing_out.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&missing_out.stdout).contains("DEF_NOT_FOUND"));
}

#[test]
fn personal_merge_applies_proxy_and_link_preferences_and_ignores_legacy_files() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state_dir = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&state_dir).unwrap();

    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    let proxy_port = free_port();
    let yaml = format!(
        r#"
version: 1
project: globalcfg
routing:
  enabled: true
  port: {proxy_port}
services:
  api:
    environments:
      local:
        command: "echo api"
        links:
          db:
            app: TablePlus
            url: "postgresql://postgres:pw@127.0.0.1:5432/app"
presets:
  local:
    api: local
defaultPreset: local
"#
    );
    fs::write(repo.join("runtree.yaml"), yaml).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    fs::write(state_dir.join("config.yaml"), "broken: [").unwrap();
    fs::write(
        personal_file(&repo, &state_dir),
        r#"configMode: merge
proxy:
  enabled: true
  url: "http://127.0.0.1:9090"
  caCert: "~/.proxyman/proxyman-ca.pem"
open:
  trustedSchemes: [postgresql]
  apps:
    TablePlus: none
"#,
    )
    .unwrap();
    let doc_out = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "doctor",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        doc_out.status.success(),
        "doctor failed: {}",
        String::from_utf8_lossy(&doc_out.stdout)
    );
    let doc_json: Value = serde_json::from_slice(&doc_out.stdout).unwrap();
    assert_eq!(
        doc_json["checks"]["config"]["sources"]["personal"]["mode"],
        "merge"
    );
    assert_eq!(
        doc_json["checks"]["portabilityWarnings"],
        serde_json::json!([])
    );
    let dry1 = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--dry-run",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(dry1.status.success());
    let dry1_json: Value = serde_json::from_slice(&dry1.stdout).unwrap();
    let svcs = dry1_json["services"].as_object().unwrap();
    let ca_env = svcs["api"]["env"]["RUNTREE_PROXY_CA_CERT"]
        .as_str()
        .unwrap_or("");
    assert!(
        !ca_env.is_empty() && !ca_env.starts_with("~/"),
        "ca_env={ca_env}"
    );

    // 3. `runtree open db --json` honors `open.apps.TablePlus: none` -> exits 0 with `printOnly: true`!
    let open_out = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "open",
            "db",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        open_out.status.success(),
        "open db failed: {}",
        String::from_utf8_lossy(&open_out.stdout)
    );
    let open_json: Value = serde_json::from_slice(&open_out.stdout).unwrap();
    assert_eq!(open_json["printOnly"], true);
    assert_eq!(open_json["launched"], false);

    // Removed checkout-local config never overrides personal settings.
    fs::write(
        repo.join("runtree.local.yaml"),
        "proxy:\n  enabled: false\n",
    )
    .unwrap();
    let dry2 = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--dry-run",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(dry2.status.success());
    let dry2_json: Value = serde_json::from_slice(&dry2.stdout).unwrap();
    assert!(
        dry2_json["services"]["api"]["env"]["RUNTREE_PROXY_CA_CERT"].is_string(),
        "personal proxy settings must still apply: {dry2_json}"
    );
}

#[test]
fn dual_mode_init_onboard_prompt_and_main_fresh_clone_wt_setup_from_example() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state_dir = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&state_dir).unwrap();

    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    // 1. Before `runtree.yaml` exists: `init --copy-prompt --json` returns `promptKind: "setup"`
    let before = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "init",
            "--copy-prompt",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(before.status.success());
    let before_json: Value = serde_json::from_slice(&before.stdout).unwrap();
    assert_eq!(before_json["promptKind"], "setup");

    // 2. Commit `runtree.yaml` + `.env.example` (fresh clone has no `.env` yet)
    fs::write(repo.join(".gitignore"), ".env\nbootstrap.marker\n").unwrap();
    fs::write(repo.join(".env.example"), "LOCAL_FLAG=from-example\n").unwrap();
    let proxy_port = free_port();
    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: freshclone
routing:
  enabled: true
  port: {proxy_port}
services:
  app:
    environments:
      local:
        prepare: [bootstrap]
        envFiles: [.env]
        command: "echo app"
worktree:
  copy: [".env"]
tasks:
  bootstrap: {{command: "echo BOOTSTRAPPED > bootstrap.marker"}}
presets:
  local:
    app: local
defaultPreset: local
"#
        ),
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    // 3. After `runtree.yaml` exists: `init --copy-prompt --json` switches to `promptKind: "onboard"`,
    //    and `prompt onboard --json` also works directly!
    let after = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "init",
            "--copy-prompt",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(after.status.success());
    let after_json: Value = serde_json::from_slice(&after.stdout).unwrap();
    assert_eq!(after_json["promptKind"], "onboard");
    let onboard_txt = after_json["prompt"].as_str().unwrap_or("");
    assert!(onboard_txt.contains("Leave all runtree configuration files intact."));
    assert!(onboard_txt.contains(".env.example"));

    let prompt_cmd = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "prompt",
            "onboard",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(prompt_cmd.status.success());
    let prompt_json: Value = serde_json::from_slice(&prompt_cmd.stdout).unwrap();
    assert_eq!(prompt_json["kind"], "onboard");

    // 4. `doctor --json` detects missing `.env` template AND emits `freshCloneHint`
    let doc = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "doctor",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(doc.status.success());
    let doc_json: Value = serde_json::from_slice(&doc.stdout).unwrap();
    assert_eq!(
        doc_json["checks"]["missingEnvTemplates"][".env"],
        ".env.example"
    );
    let expected_prefix = runtree_core::command::command_prefix(
        Some(&repo.canonicalize().unwrap()),
        Some(&state_dir),
        None,
    );
    assert!(
        doc_json["checks"]["freshCloneHint"]
            .as_str()
            .unwrap_or("")
            .contains(&format!("{expected_prefix} wt setup --from-example")),
        "expected freshCloneHint in doctor: {doc_json}"
    );

    // Initialize from example before running selected tasks.
    let setup = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "wt",
            "setup",
            "--from-example",
            "app=local",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        setup.status.success(),
        "wt setup --from-example failed: {}",
        String::from_utf8_lossy(&setup.stdout)
    );
    let setup_json: Value = serde_json::from_slice(&setup.stdout).unwrap();
    assert_eq!(setup_json["status"], "hydrated");
    assert_eq!(
        setup_json["initializedFromExample"],
        serde_json::json!([".env.example -> .env"])
    );
    assert_eq!(
        fs::read_to_string(repo.join(".env")).unwrap().trim(),
        "LOCAL_FLAG=from-example"
    );
    assert_eq!(
        fs::read_to_string(repo.join("bootstrap.marker"))
            .unwrap()
            .trim(),
        "BOOTSTRAPPED"
    );

    // Existing .env is preserved
    //    even with `--from-example --force`!
    let setup_again = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "wt",
            "setup",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(setup_again.status.success());
    let again_json: Value = serde_json::from_slice(&setup_again.stdout).unwrap();
    assert_eq!(again_json["status"], "not-configured");

    fs::write(repo.join(".env"), "LOCAL_FLAG=user-edited\n").unwrap();
    let setup_force = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "wt",
            "setup",
            "--from-example",
            "--force",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(setup_force.status.success());
    assert_eq!(
        fs::read_to_string(repo.join(".env")).unwrap().trim(),
        "LOCAL_FLAG=user-edited",
        "existing .env must NEVER be overwritten by --from-example"
    );
}

#[test]
fn init_dry_run_infers_repo_name_from_main_worktree_layout_and_includes_starter_note() {
    let tmp = TempDir::new().unwrap();
    let main_repo = tmp.path().join("my-sample-app/main");
    let state = tmp.path().join("state");
    fs::create_dir_all(&main_repo).unwrap();
    run_git(&main_repo, &["init", "-q"]);

    let out = cli_json(&main_repo, &state, &["init", "--dry-run"], 0);
    assert_eq!(out["project"], "my-sample-app");
    assert_eq!(out["projectSource"], "parentDirectory");
    assert!(out["existingConfig"].is_null());
    run_git(
        &main_repo,
        &[
            "remote",
            "add",
            "origin",
            "https://example.test/team/from-origin.git",
        ],
    );
    let remote = cli_json(&main_repo, &state, &["init", "--dry-run"], 0);
    assert_eq!(remote["projectSource"], "gitOrigin");
    assert_eq!(remote["project"], "from-origin");
    assert!(!remote.to_string().contains("example.test"));
    let path = main_repo.join("runtree.yaml");
    fs::write(
        &path,
        "version: 1\nproject: existing\nservices: {app: {environments: {local: {command: run}}}}\n",
    )
    .unwrap();
    let existing = cli_json(
        &main_repo,
        &state,
        &["init", "--dry-run", "--agents-only"],
        0,
    );
    assert_eq!(
        existing["existingConfig"],
        path.canonicalize().unwrap().to_str().unwrap()
    );
    assert_eq!(existing["projectSource"], "configuration");
    assert_eq!(existing["project"], "existing");
    assert!(!main_repo.join(".agents").exists());
    assert_eq!(out["editableTemplate"], true);
    assert!(out["note"].as_str().unwrap_or("").contains(&format!(
        "runtree --state-dir {} prompt setup",
        runtree_core::command::shell_arg(&state.to_string_lossy())
    )));
}

#[test]
fn broken_stdout_pipe_exits_cleanly_across_cli_commands() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: pipe-test
services:
  app:
    environments:
      local:
        command: ./serve
        route: true
"#,
    )
    .unwrap();

    for args in [
        &["wt", "setup", "--dry-run", "--json"][..],
        &["status", "--active", "--compact", "--json"][..],
        &["status", "--text"][..],
        &["inspect", "--text"][..],
        &["inspect", "config", "--text"][..],
        &["explain", "app=local", "--text"][..],
        &["start", "app=local", "--dry-run", "--json"][..],
        &["doctor", "--compact", "--json"][..],
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let out = runtree_cmd(&state)
            .current_dir(&repo)
            .env_remove("RUNTREE_DAEMON_SOCKET")
            .args(["--state-dir", state.to_str().unwrap()])
            .args(args)
            .stdout(std::process::Stdio::from(writer))
            .stderr(std::process::Stdio::piped())
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "closed stdout pipe panicked for {args:?}: stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            out.stderr.is_empty(),
            "unexpected stderr on broken pipe for {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn pipe_preserves_nonzero_exit_completion_pipe_flag_conflicts_and_env_explain_text() {
    use std::process::Stdio;
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&state).unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: pipe-flags
prerequisites:
  always_fail:
    command: "exit 1"
    description: "Always fails so doctor returns non-zero"
services:
  web:
    environments:
      local:
        command: ./web
        route: true
  api:
    environments:
      local:
        command: ./api
        route:
          mode: direct
          bindHost: 127.0.0.1
          hostVar: APP_HOST
        env:
          APP_URL: "http://default.example.test"
          KEEP_OR_WEB: "{{ services.web?.origin ?? null }}"
          COALESCED: "{{ services.web?.origin ?? 'https://fallback.example.test' }}"
"#,
    )
    .unwrap();

    // 1. Failing `doctor --services --text` piped into a closed reader must keep non-zero exit (not 0).
    let mut doc_child = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "doctor",
            "--services",
            "--text",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(doc_child.stdout.take());
    let doc_status = doc_child.wait().unwrap();
    assert!(
        !doc_status.success(),
        "failing doctor with broken pipe must NOT exit 0 (got {doc_status:?})"
    );

    // 2. `completion zsh` with early-closed pipe must exit 0 (not 101 panic).
    let mut comp_child = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args(["completion", "zsh"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(comp_child.stdout.take());
    let comp_out = comp_child.wait_with_output().unwrap();
    assert!(
        comp_out.status.success(),
        "completion zsh with broken pipe must exit 0, got {:?} stderr={}",
        comp_out.status,
        String::from_utf8_lossy(&comp_out.stderr)
    );

    // 3. `--json status --text` and `--text status --json` reject with exit code 2.
    for args in [
        &["--json", "status", "--text"][..],
        &["--text", "status", "--json"][..],
    ] {
        let out = runtree_cmd(&state)
            .current_dir(&repo)
            .env_remove("RUNTREE_DAEMON_SOCKET")
            .args(["--state-dir", state.to_str().unwrap()])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "args={args:?}");
    }

    // 4. Invalid `env --format` returns exit code 2 (INVALID_ARGS).
    let bad_fmt = cli_json(
        &repo,
        &state,
        &["env", "api", "--select", "api=local", "--format", "yaml"],
        2,
    );
    assert_eq!(bad_fmt["error"]["code"], "INVALID_ARGS");

    // 5. `env --explain --text` renders `coalesce:` and `optional:` lines cleanly.
    let exp_coalesce = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "env",
            "api",
            "--select",
            "api=local",
            "--explain",
            "COALESCED",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(exp_coalesce.status.success());
    let coalesce_txt = String::from_utf8_lossy(&exp_coalesce.stdout);
    assert!(coalesce_txt.contains("coalesce:"), "{coalesce_txt}");

    // 6. `start --dry-run --text` maps `route.hostVar` override cleanly (no bindHost confusion).
    let dry_txt = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "start",
            "api=local",
            "--dry-run",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(dry_txt.status.success());
    let dry_json = cli_json(
        &repo,
        &state,
        &["start", "api=local", "--dry-run", "--compact"],
        0,
    );
    assert!(
        dry_json.get("preset").is_none(),
        "compact dry-run should omit null preset: {dry_json}"
    );
}

#[test]
fn machine_layer_ownership_open_proxy_and_routing_defaults() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir(&repo).unwrap();

    let base_repo = r#"version: 1
project: ownership-demo
services:
  app:
    environments:
      local:
        command: "sleep 30"
        route: true
"#;

    // 1. Machine-only keys (`policy`, `limits`, `runtime`, `worktree.baseDir`) are rejected in BOTH
    //    repository `runtree.yaml` and personal `runtree.local.yaml`.
    let machine_only_cases = [
        ("policy", "policy:\n  confirmMode: tty-only\n"),
        ("limits", "limits:\n  maxActiveRuns: 2\n"),
        ("runtime", "runtime:\n  allowExternalReuse: false\n"),
        (
            "worktree.baseDir",
            "worktree:\n  baseDir: /tmp/runtree-wt\n",
        ),
    ];
    for (field, snippet) in machine_only_cases {
        fs::write(repo.join("runtree.yaml"), format!("{base_repo}{snippet}")).unwrap();
        let repo_err = cli_json(&repo, &state, &["inspect", "config"], 2);
        assert_eq!(
            repo_err["error"]["code"], "CONFIG_INVALID",
            "{field}: {repo_err}"
        );
        assert_eq!(
            repo_err["error"]["details"]["field"], field,
            "repo rejection field mismatch: {repo_err}"
        );

        fs::write(repo.join("runtree.yaml"), base_repo).unwrap();
        let personal = personal_file(&repo, &state);
        fs::write(&personal, format!("configMode: merge\n{snippet}")).unwrap();
        let personal_err = cli_json(&repo, &state, &["inspect", "config"], 2);
        assert_eq!(
            personal_err["error"]["code"], "CONFIG_INVALID",
            "personal {field}: {personal_err}"
        );
        assert_eq!(
            personal_err["error"]["details"]["field"], field,
            "personal rejection field mismatch: {personal_err}"
        );
        fs::remove_file(&personal).unwrap();
    }

    // 2. `open` and `proxy` are rejected in `runtree.yaml`, work from `$HOME/.runtree/config.yaml`,
    //    and are overridable per clone in `runtree.local.yaml`.
    for (field, snippet) in [
        ("open", "open:\n  schemes:\n    http: browser-a\n"),
        ("proxy", "proxy:\n  url: http://127.0.0.1:8080\n"),
    ] {
        fs::write(repo.join("runtree.yaml"), format!("{base_repo}{snippet}")).unwrap();
        let err = cli_json(&repo, &state, &["inspect", "config"], 2);
        assert_eq!(err["error"]["code"], "CONFIG_INVALID", "{field}: {err}");
        assert_eq!(err["error"]["details"]["field"], field);
    }

    fs::write(repo.join("runtree.yaml"), base_repo).unwrap();
    let cert_path = tmp.path().join("machine-cert.pem");
    let key_path = tmp.path().join("machine-key.pem");
    fs::write(&cert_path, "CERT").unwrap();
    fs::write(&key_path, "KEY").unwrap();
    let machine_port = free_port();
    write_machine_config(
        &state,
        &format!(
            r#"open:
  schemes:
    http: machine-browser
    custom: machine-custom
  trustedSchemes: [machine-scheme]
proxy:
  url: http://127.0.0.1:8080
  noProxy: "machine.internal"
routing:
  tld: dev.test
  port: {machine_port}
  bind: 127.0.0.1
  cert: "{cert}"
  key: "{key}"
"#,
            cert = cert_path.display(),
            key = key_path.display(),
        ),
    );

    let from_machine = cli_json(&repo, &state, &["inspect", "config"], 0);
    assert_eq!(
        from_machine["config"]["open"]["schemes"]["http"],
        "machine-browser"
    );
    assert_eq!(
        from_machine["config"]["open"]["trustedSchemes"],
        serde_json::json!(["machine-scheme"])
    );
    assert_eq!(
        from_machine["config"]["proxy"]["url"],
        "http://127.0.0.1:8080"
    );
    assert_eq!(from_machine["config"]["routing"]["tld"], "dev.test");
    assert_eq!(from_machine["config"]["routing"]["port"], machine_port);
    assert_eq!(from_machine["config"]["routing"]["bind"], "127.0.0.1");
    assert_eq!(
        from_machine["config"]["routing"]["cert"],
        cert_path.to_string_lossy().as_ref()
    );
    assert_eq!(
        from_machine["config"]["routing"]["key"],
        key_path.to_string_lossy().as_ref()
    );

    // Per-clone `runtree.local.yaml` overrides machine `open`, `proxy`, and `routing` defaults.
    let personal_port = free_port();
    let personal = personal_file(&repo, &state);
    fs::write(
        &personal,
        format!(
            r#"configMode: merge
open:
  schemes:
    http: clone-browser
  trustedSchemes: [clone-scheme]
proxy:
  url: http://127.0.0.1:9090
  noProxy: "clone.internal"
routing:
  port: {personal_port}
"#
        ),
    )
    .unwrap();
    let from_personal = cli_json(&repo, &state, &["inspect", "config"], 0);
    assert_eq!(
        from_personal["config"]["open"]["schemes"]["http"],
        "clone-browser"
    );
    assert_eq!(
        from_personal["config"]["open"]["schemes"]["custom"],
        "machine-custom"
    );
    assert_eq!(
        from_personal["config"]["open"]["trustedSchemes"],
        serde_json::json!(["machine-scheme", "clone-scheme"])
    );
    assert_eq!(
        from_personal["config"]["proxy"]["url"],
        "http://127.0.0.1:9090"
    );
    assert_eq!(from_personal["config"]["routing"]["port"], personal_port);
    assert_eq!(from_personal["config"]["routing"]["tld"], "dev.test");
    fs::remove_file(&personal).unwrap();

    // Explicit repo `routing` fields override machine defaults, while `routing.mode: direct` is untouched.
    let repo_port = free_port();
    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"version: 1
project: ownership-demo
routing:
  tld: repo.test
  port: {repo_port}
services:
  app:
    environments:
      local:
        command: "sleep 30"
        route: true
"#
        ),
    )
    .unwrap();
    let from_repo = cli_json(&repo, &state, &["inspect", "config"], 0);
    assert_eq!(from_repo["config"]["routing"]["tld"], "repo.test");
    assert_eq!(from_repo["config"]["routing"]["port"], repo_port);
    assert_eq!(from_repo["config"]["routing"]["bind"], "127.0.0.1");

    fs::write(
        repo.join("runtree.yaml"),
        r#"version: 1
project: direct-demo
routing:
  mode: direct
services:
  app:
    environments:
      local:
        command: "sleep 30"
        route: true
"#,
    )
    .unwrap();
    let direct = cli_json(&repo, &state, &["inspect", "config"], 0);
    assert_eq!(direct["config"]["routing"]["mode"], "direct");
    assert_ne!(direct["config"]["routing"]["tld"], "dev.test");
    assert_ne!(direct["config"]["routing"]["port"], machine_port);
    assert!(direct["config"]["routing"].get("cert").is_none());
    assert!(direct["config"]["routing"].get("key").is_none());
}

#[test]
fn machine_config_malformed_fails_closed_inspect_paths_and_schema() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir(&repo).unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"version: 1
project: machine-inspect
services:
  app:
    environments:
      local:
        command: "sleep 30"
"#,
    )
    .unwrap();

    // 1. Malformed `$HOME/.runtree/config.yaml` fails closed with `CONFIG_PARSE_ERROR` across commands.
    let cfg_path = write_machine_config(&state, "policy:\n  confirmMode: [unclosed\n");
    let inspect_err = cli_json(&repo, &state, &["inspect", "config"], 2);
    assert_eq!(inspect_err["error"]["code"], "CONFIG_PARSE_ERROR");
    let start_err = cli_json(&repo, &state, &["start", "app=local", "--dry-run"], 2);
    assert_eq!(start_err["error"]["code"], "CONFIG_PARSE_ERROR");
    let paths_diag = cli_json(&repo, &state, &["inspect", "config", "--paths"], 0);
    assert_eq!(paths_diag["diagnostic"]["code"], "CONFIG_PARSE_ERROR");

    // 2. Valid machine config surfaces cleanly in `inspect config --paths` (`--json` and `--text`)
    //    with zero legacy migration warnings.
    let wt_base = tmp.path().join("all-worktrees");
    write_machine_config(
        &state,
        &format!(
            r#"policy:
  confirmMode: tty-only
limits:
  maxActiveRuns: 3
  idleTimeout: 15m
runtime:
  allowExternalReuse: false
worktree:
  baseDir: "{}"
"#,
            wt_base.display()
        ),
    );
    let paths_json = cli_json(&repo, &state, &["inspect", "config", "--paths"], 0);
    assert!(paths_json.get("diagnostic").is_none());
    assert!(paths_json.get("userConfigWarnings").is_none());
    let machine = &paths_json["machine"];
    assert_eq!(machine["systemPath"], "/etc/runtree/config.yaml");
    assert_eq!(machine["userPath"], cfg_path.to_string_lossy().as_ref());
    assert_eq!(
        machine["activePaths"],
        serde_json::json!([cfg_path.to_string_lossy().as_ref()])
    );
    assert_eq!(machine["confirmMode"], "tty-only");
    assert_eq!(
        machine["confirmModeSource"],
        cfg_path.to_string_lossy().as_ref()
    );
    assert_eq!(machine["maxActiveRuns"], 3);
    assert_eq!(machine["idleTimeoutSecs"], 900);
    assert_eq!(machine["allowExternalReuse"], false);
    assert_eq!(
        machine["worktreeBaseDir"],
        wt_base.to_string_lossy().as_ref()
    );

    let paths_text_out = state_command(&state)
        .current_dir(&repo)
        .args(["inspect", "config", "--paths", "--text"])
        .output()
        .unwrap();
    assert_eq!(paths_text_out.status.code(), Some(0));
    let paths_text = String::from_utf8_lossy(&paths_text_out.stdout);
    assert!(paths_text.contains("Machine (system):"), "{paths_text}");
    assert!(paths_text.contains("Machine (user):"), "{paths_text}");
    assert!(
        paths_text.contains("policy.confirmMode=tty-only"),
        "{paths_text}"
    );
    assert!(
        paths_text.contains("limits.maxActiveRuns=3"),
        "{paths_text}"
    );
    assert!(
        paths_text.contains("limits.idleTimeout=15m"),
        "{paths_text}"
    );
    assert!(
        paths_text.contains("runtime.allowExternalReuse=false"),
        "{paths_text}"
    );
    assert!(
        paths_text.contains(&format!("worktree.baseDir={}", wt_base.display())),
        "{paths_text}"
    );
    assert!(!paths_text.contains("Warning:"), "{paths_text}");

    // 3. `runtree docs --schema machine` outputs valid JSON schema with all machine config keys.
    let schema_out = state_command(&state)
        .current_dir(&repo)
        .args(["docs", "--schema", "machine"])
        .output()
        .unwrap();
    assert_eq!(schema_out.status.code(), Some(0));
    let schema: Value = serde_json::from_slice(&schema_out.stdout).unwrap();
    let props = schema["properties"].as_object().unwrap();
    for key in [
        "policy", "limits", "runtime", "open", "proxy", "routing", "worktree",
    ] {
        assert!(
            props.contains_key(key),
            "machine schema missing `{key}` property: {schema}"
        );
    }
}
