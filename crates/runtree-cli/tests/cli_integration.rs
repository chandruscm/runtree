use serde_json::Value;
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use tempfile::TempDir;

/// RAII test guard ensuring isolated test daemons are ALWAYS shut down (even on panic/assertion failure).
/// Declare AFTER `TempDir` so Rust drops this guard BEFORE removing the temporary directory.
struct DaemonGuard {
    state_dir: Option<PathBuf>,
    socket_path: Option<PathBuf>,
}

impl DaemonGuard {
    fn for_socket(sock: &Path) -> Self {
        Self {
            state_dir: None,
            socket_path: Some(sock.to_path_buf()),
        }
    }

    fn for_state_dir(dir: &Path) -> Self {
        Self {
            state_dir: Some(dir.to_path_buf()),
            socket_path: None,
        }
    }
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        let (mut cmd, meta_path) = if let Some(ref dir) = self.state_dir {
            (state_command(dir), Some(dir.join("daemon.json")))
        } else if let Some(ref sock) = self.socket_path {
            let mut cmd = Command::new(runtree_bin());
            cmd.env("RUNTREE_DAEMON_SOCKET", sock);
            (cmd, sock.parent().map(|p| p.join("daemon.json")))
        } else {
            return;
        };
        let _ = cmd.args(["daemon", "stop", "--json"]).output();

        // Fallback: if the daemon failed to respond (e.g. sandbox EPERM), terminate PID from daemon.json
        if let Some(mp) = meta_path
            && let Ok(raw) = fs::read_to_string(&mp)
            && let Ok(v) = serde_json::from_str::<Value>(&raw)
            && let Some(pid) = v["pid"].as_u64()
            && pid > 1
        {
            let _ = Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .output();
        }
    }
}

struct ChildGuard(Option<Child>);

impl ChildGuard {
    fn new(child: Child) -> Self {
        Self(Some(child))
    }

    fn id(&self) -> u32 {
        self.0.as_ref().expect("child present").id()
    }

    fn take(mut self) -> Child {
        self.0.take().expect("child present")
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn runtree_bin() -> &'static str {
    env!("CARGO_BIN_EXE_runtree")
}

fn state_command(state: &Path) -> Command {
    let mut cmd = Command::new(runtree_bin());
    cmd.env_remove("RUNTREE_DAEMON_SOCKET")
        .arg("--state-dir")
        .arg(state);
    cmd
}

/// Allocates a collision-free loopback port outside the macOS/Linux OS ephemeral ranges
/// (`32768..=65535`) so parallel integration tests never race over dropped port-0 sockets.
fn free_port() -> u16 {
    use std::sync::atomic::{AtomicU16, Ordering};
    static NEXT_OFFSET: AtomicU16 = AtomicU16::new(0);
    const BASE: u16 = 20_000;
    const SPAN: u16 = 11_000;

    let pid_seed = (std::process::id() as u16).wrapping_mul(137);
    for _ in 0..SPAN {
        let offset = NEXT_OFFSET.fetch_add(1, Ordering::Relaxed);
        let candidate = BASE + (pid_seed.wrapping_add(offset) % SPAN);
        if TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, candidate)).is_ok()
            && TcpListener::bind((std::net::Ipv6Addr::LOCALHOST, candidate)).is_ok()
        {
            return candidate;
        }
    }
    panic!("exhausted test loopback port range");
}

// HTTPServer (including `python3 -m http.server`) calls getfqdn between bind
// and listen. That lookup can outlast the readiness deadline on macOS runners.
fn install_loopback_server(root: &Path) {
    fs::write(
        root.join("loopback.py"),
        r#"import http.server, socketserver, sys

class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

def serve(port, handler=http.server.SimpleHTTPRequestHandler):
    with Server(("127.0.0.1", port), handler) as server:
        if port == 0:
            print(server.server_address[1], flush=True)
        server.serve_forever()

if __name__ == "__main__":
    serve(int(sys.argv[1]))
"#,
    )
    .unwrap();
}

fn run_git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git exec");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}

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
    assert!(
        inspected["userConfigWarnings"]
            .to_string()
            .contains("trustedSchemes")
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
    let warnings = automatic["userConfigWarnings"].to_string();
    for name in [
        "config.yml",
        "config.yaml",
        "runtree.local.yaml",
        "allowExternalReuse",
    ] {
        assert!(warnings.contains(name), "{warnings}");
    }
    assert_eq!(
        run(&["inspect", "config", "--paths"], 0)["userConfigWarnings"],
        automatic["userConfigWarnings"]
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
    let yaml = "version: 1\nproject: test\nopen: { trustedSchemes: [custom] }\nservices: {app: {environments: {local: {command: run}}}}\n";
    fs::write(repo.join("runtree.yaml"), yaml).unwrap();
    let result = run(&["init", "--personal", "--from-repo"], 0);
    let file = Path::new(result["path"].as_str().unwrap());
    assert!(!fs::read_to_string(file).unwrap().contains("trustedSchemes"));
    assert!(
        result["warning"]
            .as_str()
            .unwrap()
            .contains("trustedSchemes")
    );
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

fn personal_file(repo: &Path, state: &Path) -> std::path::PathBuf {
    let report = cli_json(repo, state, &["inspect", "config", "--paths"], 0);
    let path = std::path::PathBuf::from(report["personal"]["path"].as_str().unwrap());
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    path
}

fn cli_json(repo: &Path, state: &Path, args: &[&str], exit: i32) -> Value {
    let output = state_command(state)
        .current_dir(repo)
        .arg("--json")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(exit), "{args:?}: {output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn contexts_resolve_before_inputs_and_preserve_structured_values() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let run = |args: &[&str], code| cli_json(root, &state, args, code);
    fs::write(root.join(".card"), "READ_FROM_FILE=yes\n").unwrap();
    let file = root.join("runtree.yaml");
    let config = r#"
version: 1
project: sample
contexts:
  size:
    card:
      values:
        dims: {w: 100, h: 150, tags: [one, two]}
        key: h
        url: https://card.test
    wide: {}
tasks:
  prepare:
    command: 'echo {{ contexts.size.name }} > prepared'
services:
  device:
    environments:
      desk: {bind: {size: card}, url: "{{ contexts.size.values.url }}"}
      wall: {bind: {size: wide}, exports: {type: wall}}
      free: {bind: {size: null}, exports: {type: any}}
  template:
    environments:
      one: {bind: {size: card}, exports: {type: fixed}}
      two: {bind: {size: wide}, exports: {type: full}, confirm: true}
      guarded: {bind: {size: card}, exports: {type: fixed}, confirm: true}
  view:
    environments:
      local:
        command: sleep 50
        prepare: [prepare]
        envCommand: 'echo called >> count; echo OTHER=1'
        envFiles: [{path: ".{{ contexts.size.name }}", required: true}]
        env:
          SIZE: "{{ contexts.size.name }}"
          TAG: "{{ contexts.size.values.dims.tags.1 }}"
        exports:
          base: "{{ contexts.size.values.dims }}"
        exportsPatch:
          base: {"{{ contexts.size.values.key }}": 200}
        envJson:
          SETTINGS: "{{ services.view.exports.base }}"
        envJsonPatch:
          SETTINGS: {tags: null}
        verify:
          size: {command: 'test "$SIZE" = "{{ contexts.size.name }}"'}
"#;
    fs::write(&file, config.replace("bind: {size: null}, ", "")).unwrap();
    let omitted = run(&["explain", "device=desk"], 2);
    assert_eq!(omitted["error"]["code"], "CONFIG_INVALID");
    assert_eq!(
        omitted["error"]["details"]["field"],
        "services.device.environments.free"
    );
    assert!(omitted["error"]["details"]["line"].is_number());
    assert!(
        omitted["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("size: null")
    );
    fs::write(&file, config).unwrap();
    let independent = run(&["explain", "device=free", "template=one"], 0);
    assert_eq!(
        independent["contexts"]["size"]["boundBy"],
        serde_json::json!(["template=one"])
    );
    for args in [
        &["explain", "view=local"][..],
        &["start", "view=local", "--dry-run"],
        &["doctor", "--services", "--select", "view=local"],
    ] {
        let err = run(args, 2);
        assert_eq!(err["error"]["code"], "INCOMPLETE_SELECTION");
        assert_eq!(
            err["error"]["details"]["missingContexts"]["size"]["providers"],
            serde_json::json!(["device=desk", "template=guarded", "template=one"])
        );
        assert_eq!(
            err["error"]["details"]["missingContexts"]["size"]["protected"],
            serde_json::json!(["template=guarded"])
        );
        assert!(
            err["error"]["message"]
                .as_str()
                .unwrap()
                .contains("template=guarded (Requires confirmation)")
        );
        assert!(
            err["error"]["details"]["fields"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("tasks.prepare.command"))
        );
    }
    let conflict = run(&["start", "device=desk", "template=two", "view=local"], 2);
    assert_eq!(
        conflict["error"]["details"]["conflicts"][0]["binding"]["context"],
        "size"
    );
    assert_eq!(
        conflict["error"]["details"]["suggestions"],
        serde_json::json!(["template=guarded", "template=one"])
    );
    let unavailable = run(&["explain", "view=local", "device=wall"], 2);
    assert_eq!(unavailable["error"]["code"], "CONTEXT_PROPERTY_UNAVAILABLE");
    let plan = run(&["explain", "device=desk", "view=local", "template=one"], 0);
    assert_eq!(
        plan["contexts"]["size"],
        serde_json::json!({"name":"card","boundBy":["device=desk","template=one"]})
    );
    assert!(!plan.to_string().contains("https://card.test"));
    assert!(!root.join("count").exists() && !root.join("prepared").exists());
    let dry = run(
        &[
            "start",
            "template=one",
            "device=desk",
            "view=local",
            "--dry-run",
        ],
        0,
    );
    assert_eq!(dry["contexts"], plan["contexts"]);
    assert_eq!(dry["id"], plan["id"]);
    let env = &dry["services"]["view"]["env"];
    assert_eq!(env["TAG"], "two");
    assert_eq!(env["READ_FROM_FILE"], "yes");
    assert_eq!(env["SETTINGS"], r#"{"h":200,"w":100}"#);
    let live = run(
        &[
            "start",
            "device=desk",
            "view=local",
            "template=one",
            "--compact",
        ],
        0,
    );
    assert_eq!(live["id"], plan["id"]);
    assert_eq!(fs::read_to_string(root.join("prepared")).unwrap(), "card\n");
    let id = live["id"].as_str().unwrap();
    let trace = run(&["env", "view", "--id", id, "--explain", "SETTINGS"], 0);
    let sources = trace["sources"].to_string();
    assert!(
        sources.contains("services.device.environments.desk.bind.size"),
        "{sources}"
    );
    assert!(sources.contains("contexts.size.values.dims"));
    run(&["verify", "--id", id, "--check", "view.size"], 0);
    let file_trace = run(
        &["env", "view", "--id", id, "--explain", "READ_FROM_FILE"],
        0,
    );
    assert!(
        file_trace["sources"]
            .to_string()
            .contains("contexts.size.name")
    );
    run(&["stop", "--id", id], 0);
    fs::write(
        &file,
        config.replace("contexts.size.values.key", "contexts.unknown.values.key"),
    )
    .unwrap();
    let err = run(&["explain", "device=desk"], 2);
    assert_eq!(err["error"]["code"], "CONTEXT_NOT_FOUND");
    assert!(err["error"]["details"]["line"].is_number());
    fs::write(
        &file,
        format!("{config}\npresets: {{broken: {{view: local}}}}\n"),
    )
    .unwrap();
    assert_eq!(
        run(&["explain", "device=desk"], 2)["error"]["code"],
        "INCOMPLETE_PRESET"
    );
}

#[test]
fn environment_explanations_follow_live_bindings_and_redact_overrides() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let run = |args: &[&str], code| cli_json(root, &state, args, code);
    fs::write(
        root.join(".settings"),
        "SETTINGS={}\nPRIVATE_KEY=canary-from-file\n",
    )
    .unwrap();
    fs::write(
        root.join("runtree.yaml"),
        r#"
version: 1
project: provenance
routing: {mode: direct}
services:
  data:
    environments:
      one: {exports: {base: {url: 'https://one.test'}, base.url: 'https://override.test'}}
      two: {exports: {base: {url: 'https://two.test'}}}
  api:
    environments:
      net:
        url: "{{ services.data.exports.base.url }}"
        exports: {map: "{{ services.data.exports.base }}"}
        exportsPatch: {map: {host: "{{ hostname }}"}}
  app:
    environments:
      dev:
        command: sleep 50
        route: true
        envFiles: [.settings]
        secrets: [PRIVATE_KEY]
        envCommand: { command: 'echo fetch >> count; echo SETTINGS={}', sensitive: false }
        env: {PORT: '123', ALIAS: '{{ env.PRIVATE_KEY }}', SETTINGS: '{}'}
        envJson: {SETTINGS: "{{ services.api.exports.map }}"}
        envJsonPatch: {SETTINGS: {enabled: true}}
"#,
    )
    .unwrap();
    let result = run(
        &[
            "env",
            "app",
            "--select",
            "app=dev",
            "--select",
            "api=net",
            "--select",
            "data=one",
            "--explain",
            "SETTINGS",
        ],
        0,
    );
    assert_eq!(result["basis"], "currentConfiguration");
    assert_eq!(fs::read_to_string(root.join("count")).unwrap(), "fetch\n");
    assert!(result["value"].as_str().unwrap().contains("one.test"));
    let sources = result["sources"].to_string();
    for field in [
        ".settings",
        "envCommand.SETTINGS",
        "env.SETTINGS",
        "envJson.SETTINGS",
        "envJsonPatch.SETTINGS",
        "exportsPatch.map/host",
        "services.api.environments.net.url",
        "services.data.environments.one.exports.base/url",
    ] {
        assert!(sources.contains(field), "{field}: {sources}");
    }
    assert!(!result.to_string().contains("canary"));
    let live = run(&["start", "app=dev", "data=one", "api=net", "--compact"], 0);
    let id = live["id"].as_str().unwrap();
    let other = run(&["start", "app=dev", "data=two", "api=net", "--compact"], 0);
    assert_ne!(other["id"], id);
    let err = run(&["env", "app", "--explain", "PORT"], 5);
    assert_eq!(err["error"]["code"], "AMBIGUOUS_RUN");
    let port = run(&["env", "app", "--id", id, "--explain", "PORT"], 0);
    assert_eq!(port["sources"][0]["source"], "live.app.route.PORT");
    assert_eq!(port["value"], live["services"]["app"]["port"].to_string());
    let configured = run(
        &[
            "env",
            "app",
            "--id",
            id,
            "--explain",
            "PORT",
            "--configured",
        ],
        0,
    );
    assert_eq!(configured["value"], "123");
    let alias = run(&["env", "app", "--id", id, "--explain", "ALIAS"], 0);
    assert!(!alias.to_string().contains("canary"));
    assert_eq!(alias["value"], "***REDACTED***");
    let injected = run(
        &["env", "app", "--id", id, "--explain", "RUNTREE_URL_API"],
        0,
    );
    assert!(
        injected["sources"]
            .to_string()
            .contains("services.data.exports.base.url")
    );
    assert_eq!(injected["value"], "https://override.test");
    assert!(!injected["sources"].to_string().contains("exports.base/url"));
    assert_eq!(
        run(&["env", "app", "--id", id, "--explain", "MISSING"], 3)["error"]["code"],
        "ENV_VARIABLE_NOT_FOUND"
    );
    run(&["stop", "--all"], 0);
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
    let mut child = Command::new(runtree_bin())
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
fn live_computed_keys_are_isolated_across_selections_and_visible_to_tasks() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let run = |args: &[&str], code| cli_json(root, &state, args, code);
    let file = root.join("runtree.yaml");
    let yaml = r#"
version: 1
project: bindings
services:
  region:
    environments:
      east: {exports: {key: east}}
      west: {exports: {key: west}}
  app:
    environments:
      dev:
        command: sleep 50
        ports: [stream]
        beforeStart: [record]
        exports:
          addresses: {stale: true}
        exportsPatch:
          addresses:
            "worker-{{ ports.stream }}": "{{ run.id }}"
            "${RUNTREE_TEST_UNUSED:-stale}": null
        envJson: {MAP: "{{ services.app.exports.addresses }}"}
tasks:
  record:
    envJson:
      ROW: {"{{ services.region.exports.key }}": "{{ services.app.exports.addresses }}"}
    envJsonPatch:
      ROW: {"{{ services.region.exports.key }}": {seen: true}}
    command: 'printf "%s" "$ROW" > "{{ run.id }}.json"'
"#;
    fs::write(&file, yaml).unwrap();
    let err = run(&["explain", "app=dev"], 2);
    assert!(err["error"].to_string().contains("region"));
    let mut runs = vec![];
    for region in ["east", "west"] {
        let pair = format!("region={region}");
        let preview = run(&["start", "app=dev", &pair, "--dry-run"], 0);
        let live = run(&["start", &pair, "app=dev", "--compact"], 0);
        assert_eq!(live["id"], preview["id"]);
        let id = live["id"].as_str().unwrap();
        let port = live["services"]["app"]["ports"]["stream"].as_u64().unwrap();
        let row: Value =
            serde_json::from_slice(&fs::read(root.join(format!("{id}.json"))).unwrap()).unwrap();
        assert_eq!(
            row,
            serde_json::json!({(region): {(format!("worker-{port}")): id, "seen": true}})
        );
        runs.push(live);
    }
    assert_ne!(runs[0]["id"], runs[1]["id"]);
    assert_ne!(
        runs[0]["services"]["app"]["ports"],
        runs[1]["services"]["app"]["ports"]
    );
    for live in runs {
        let id = live["id"].as_str().unwrap();
        let port = live["services"]["app"]["ports"]["stream"].as_u64().unwrap();
        let trace = run(&["env", "app", "--id", id, "--explain", "MAP"], 0);
        assert_eq!(trace["value"], format!(r#"{{"worker-{port}":"{id}"}}"#));
        run(&["stop", "--id", id], 0);
    }
    let preparation = yaml
        .split_once("\ntasks:")
        .unwrap()
        .0
        .replace("beforeStart", "prepare");
    fs::write(file, format!("{preparation}\ntasks:\n  record:\n    command: true-command\n    envJson:\n      ROW: {{\"{{{{ services.region.exports.key }}}}\": 42}}\n")).unwrap();
    let err = run(&["explain", "app=dev", "region=east"], 2);
    assert_eq!(err["error"]["code"], "INVALID_PREPARATION");
}

#[test]
fn computed_export_names_resolve_before_their_consumers_and_preserve_sibling_independence() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let run = |args: &[&str], code| cli_json(root, &state, args, code);
    let file = root.join("runtree.yaml");
    let yaml = r#"
version: 1
project: names
services:
  region:
    environments:
      us: {exports: {id: us, number: 2}}
      eu: {exports: {id: eu, number: 2}}
  settings:
    environments:
      dev:
        envCommand: { command: 'echo fetch >> count; echo VALUE=us; echo PRIVATE_KEY=canary-key', sensitive: false }
        secrets: [PRIVATE_KEY]
        exports:
          code: "{{ services.region.exports.id }}"
          urls:
            eu: https://eu.test
            us: https://us.test
          names:
            - "slot-{{ services.region.exports.number }}": "{{ services.settings.exports.code }}"
          extra:
            "{{ env.VALUE }}": "{{ services.settings.exports.extra.eu }}"
            eu: 42
          hidden:
            "{{ env.PRIVATE_KEY }}": true
          collision:
            "{{ services.settings.exports.code }}": {a: 1}
            us: {b: 2}
          reverse:
            us: {b: 2}
            "{{ services.settings.exports.code }}": {a: 1}
        exportsPatch:
          urls:
            "{{ services.settings.exports.names.0.slot-2 }}": "{{ services.api.origin }}"
  api:
    environments:
      dev: {url: "{{ services.settings.exports.urls.eu }}"}
  app:
    environments:
      dev:
        command: sleep 50
        envJson:
          MAP: "{{ services.settings.exports.urls }}"
          EXTRA: "{{ services.settings.exports.extra.us }}"
          A: "{{ services.settings.exports.collision.us }}"
          B: "{{ services.settings.exports.reverse.us }}"
          PRIVATE_ALIAS: "{{ services.settings.exports.hidden }}"
"#;
    fs::write(&file, yaml).unwrap();
    run(
        &["explain", "app=dev", "region=us", "settings=dev", "api=dev"],
        0,
    );
    assert!(!root.join("count").exists());
    let result = run(
        &[
            "start",
            "app=dev",
            "region=us",
            "settings=dev",
            "api=dev",
            "--dry-run",
        ],
        0,
    );
    assert_eq!(fs::read_to_string(root.join("count")).unwrap(), "fetch\n");
    let env = &result["services"]["app"]["env"];
    assert_eq!(
        env["MAP"],
        r#"{"eu":"https://eu.test","us":"https://eu.test"}"#
    );
    assert_eq!(env["EXTRA"], "42");
    assert_eq!(env["A"], r#"{"b":2}"#);
    assert_eq!(env["B"], r#"{"a":1}"#);
    assert!(!result.to_string().contains("canary-key"));
    for (variable, expected) in [("MAP", "replace"), ("B", "overwrite")] {
        let trace = run(
            &[
                "env",
                "app",
                "--select",
                "region=us",
                "--select",
                "settings=dev",
                "--select",
                "app=dev",
                "--select",
                "api=dev",
                "--explain",
                variable,
            ],
            0,
        );
        assert!(trace["sources"].to_string().contains("~name"));
        assert!(trace["sources"].to_string().contains("region.exports.id"));
        assert!(trace["sources"].to_string().contains(expected));
        assert!(!trace.to_string().contains("canary-key"));
    }
    let err = run(
        &["explain", "app=dev", "region=eu", "settings=dev", "api=dev"],
        2,
    );
    assert_eq!(err["error"]["code"], "CYCLIC_DEPENDENCY");
    let replaced = |key| {
        fs::write(
            &file,
            yaml.replace("{{ services.settings.exports.names.0.slot-2 }}", key),
        )
        .unwrap()
    };
    replaced("worker-{{ env.PRIVATE_KEY }}");
    run(
        &["explain", "app=dev", "region=us", "settings=dev", "api=dev"],
        0,
    );
    replaced("${PRIVATE_KEY:-canary}");
    let err = run(
        &["explain", "app=dev", "region=us", "settings=dev", "api=dev"],
        2,
    );
    assert_eq!(err["error"]["code"], "TEMPLATE_CONTEXT_UNAVAILABLE");
    assert!(!err.to_string().contains("canary"));
    assert_eq!(
        fs::read_to_string(root.join("count")).unwrap(),
        "fetch\nfetch\nfetch\n"
    );
}

#[test]
fn structured_environment_keys_follow_selection_and_patch_order() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let run = |args: &[&str], code| cli_json(root, &state, args, code);
    fs::write(
        root.join(".settings"),
        "PRIVATE_KEY=canary-key\nDOC={\"${MISSING}\":true,\"drop\":1}\n",
    )
    .unwrap();
    fs::write(
        root.join("runtree.yaml"),
        r#"
version: 1
project: names
services:
  region:
    environments:
      us: {exports: {id: us}}
  app:
    environments:
      dev:
        command: sleep 50
        envFiles: [.settings]
        secrets: [PRIVATE_KEY]
        env: {NAME: us}
        envJson:
          LIST:
            - us: {first: true}
              "{{ services.region.exports.id }}": {second: 2}
            - "{{ env.NAME }}": 1
              us: false
          HIDDEN: {"alias-{{ env.PRIVATE_KEY }}": true}
        envJsonPatch:
          DOC:
            "${RUNTREE_TEST_MISSING:-drop}": null
            "api-{{ environment }}-{{ env.NAME }}": [1, true]
"#,
    )
    .unwrap();
    let err = run(&["explain", "app=dev"], 2);
    assert!(err.to_string().contains("envJson.LIST"));
    let result = run(&["start", "app=dev", "region=us", "--dry-run"], 0);
    let env = &result["services"]["app"]["env"];
    assert_eq!(env["LIST"], r#"[{"us":{"second":2}},{"us":false}]"#);
    assert_eq!(env["DOC"], r#"{"${MISSING}":true,"api-dev-us":[1,true]}"#);
    assert_eq!(env["HIDDEN"], "***REDACTED***");
    assert!(!result.to_string().contains("canary-key"));
    let trace = run(
        &[
            "env",
            "app",
            "--select",
            "region=us",
            "--select",
            "app=dev",
            "--explain",
            "LIST",
        ],
        0,
    );
    assert!(trace["sources"].to_string().contains("region.exports.id"));
    assert!(trace["sources"].to_string().contains("overwrites"));
    let trace = run(
        &[
            "env",
            "app",
            "--select",
            "region=us",
            "--select",
            "app=dev",
            "--explain",
            "DOC",
        ],
        0,
    );
    for op in ["remove", "add"] {
        assert!(trace["sources"].to_string().contains(op));
    }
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
fn walkthrough_and_advanced_example_deliver_selected_values_to_the_client() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let install_example = |section| {
        let doc = runtree_core::docs::render_doc_section(section).unwrap();
        let yaml = doc
            .split_once("```yaml\n")
            .unwrap()
            .1
            .split_once("```")
            .unwrap()
            .0;
        fs::write(root.join("runtree.yaml"), yaml).unwrap();
    };
    install_loopback_server(root);
    for tool in ["serve-api", "serve-client"] {
        fs::write(
            root.join(tool),
            r#"#!/usr/bin/env python3
import http.server, json, os, sys
from loopback import serve
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type","application/json")
        self.end_headers()
        settings = os.getenv("ENDPOINTS") or json.dumps({"api": os.getenv("API_URL")})
        self.wfile.write((settings if self.path == "/settings" else "{}").encode())
serve(int(sys.argv[2]), Handler)
"#,
        )
        .unwrap();
        assert!(
            Command::new("chmod")
                .current_dir(root)
                .args(["+x", tool])
                .status()
                .unwrap()
                .success()
        );
    }
    let run = |args: &[&str]| cli_json(root, &state, args, 0);
    install_example("walkthrough");
    let missing = cli_json(root, &state, &["explain", "client=local"], 2);
    assert_eq!(missing["error"]["code"], "INCOMPLETE_SELECTION");
    let mut ids = Vec::new();
    for api in ["api=hosted", "api=local"] {
        let dry = run(&["start", "client=local", api, "--dry-run"]);
        let live = run(&["start", "client=local", api, "--compact"]);
        assert_eq!(dry["id"], live["id"]);
        assert_eq!(live["verify"]["passed"], 1);
        let id = live["id"].as_str().unwrap();
        let trace = run(&["env", "client", "--id", id, "--explain", "API_URL"]);
        let expected = if api == "api=hosted" {
            "https://api.example.test".to_owned()
        } else {
            format!("http://127.0.0.1:{}", live["services"]["api"]["port"])
        };
        assert_eq!(trace["value"], expected);
        ids.push(id.to_owned());
    }
    assert_ne!(ids[0], ids[1]);
    for id in ids {
        assert_eq!(
            run(&["verify", "--id", &id, "--check", "client.settings"])["passed"],
            1
        );
        run(&["stop", "--id", &id]);
    }
    install_example("templates");
    for (slot, key) in [("slot=first", "primary"), ("slot=second", "secondary")] {
        let dry = run(&["start", "api=local", slot, "client=local", "--dry-run"]);
        let live = run(&["start", "client=local", "api=local", slot, "--compact"]);
        assert_eq!(dry["id"], live["id"]);
        assert_eq!(live["verify"]["passed"], 1);
        let id = live["id"].as_str().unwrap();
        let trace = run(&["env", "client", "--id", id, "--explain", "ENDPOINTS"]);
        let mut expected = serde_json::json!({"primary":"https://one.example.test","secondary":"https://two.example.test"});
        expected[key] = format!("http://127.0.0.1:{}", live["services"]["api"]["port"]).into();
        assert_eq!(
            serde_json::from_str::<Value>(trace["value"].as_str().unwrap()).unwrap(),
            expected
        );
        assert_eq!(
            run(&["verify", "--id", id, "--check", "client.settings"])["passed"],
            1
        );
        run(&["stop", "--id", id]);
    }
}

#[test]
fn derived_endpoints_are_validated_offline_and_used_live() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let run = |args: &[&str], code| cli_json(root, &state, args, code);
    let file = root.join("runtree.yaml");
    let config = r#"
version: 1
project: derived
services:
  inputs:
    environments:
      dev:
        exports:
          hosts: {api: "https://data.example.org:8443/path"}
          sibling: "{{ services.api.origin }}"
          alias: "{{ services.inputs.exports.hosts.api }}"
  api:
    environments:
      net:
        url: "{{ services.inputs.exports.alias }}"
  app:
    environments:
      dev:
        command: sleep 30
        env: {SOCKET: "{{ services.api.wsOrigin }}"}
        verify:
          url:
            command: 'test "$SOCKET" = wss://data.example.org:8443 && test "$RUNTREE_URL_API" = https://data.example.org:8443/path'
"#;
    for (value, code) in [
        ("{{ env.SECRET }}", "TEMPLATE_CONTEXT_UNAVAILABLE"),
        ("{{ services.api.origin }}", "CYCLIC_DEPENDENCY"),
        (
            "{{ services.inputs.exports.missing }}",
            "SERVICE_PROPERTY_UNAVAILABLE",
        ),
        ("ftp://data.example.org/path", "INVALID_RESOLVED_URL"),
        (
            "https://user:canary@data.example.org",
            "INVALID_RESOLVED_URL",
        ),
    ] {
        fs::write(
            &file,
            config.replace("https://data.example.org:8443/path", value),
        )
        .unwrap();
        let res = run(&["explain", "api=net", "inputs=dev"], 2);
        assert_eq!(res["error"]["code"], code, "{res}");
        assert!(!res.to_string().contains("canary"));
    }
    fs::write(&file, config).unwrap();
    let missing = run(&["explain", "api=net"], 2);
    assert_eq!(missing["error"]["code"], "INCOMPLETE_SELECTION");
    assert_eq!(
        missing["error"]["details"]["field"],
        "services.api.environments.net.url"
    );
    let plan = run(&["explain", "api=net", "inputs=dev"], 0);
    assert_eq!(plan["services"]["api"]["readsFrom"][0], "inputs");
    assert_eq!(plan["services"]["api"]["waitsFor"], serde_json::json!([]));
    let dry = run(
        &["start", "api=net", "inputs=dev", "app=dev", "--dry-run"],
        0,
    );
    assert_eq!(
        dry["services"]["api"]["url"],
        "https://data.example.org:8443/path"
    );
    let live = run(
        &["start", "inputs=dev", "app=dev", "api=net", "--compact"],
        0,
    );
    assert_eq!(live["id"], dry["id"]);
    assert_eq!(live["verify"]["passed"], 1);
    assert_eq!(
        live["services"]["api"]["url"],
        dry["services"]["api"]["url"]
    );
}

#[test]
fn export_patches_publish_final_native_values_and_order_only_related_leaves() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let run = |args: &[&str], code| cli_json(root, &state, args, code);
    let file = root.join("runtree.yaml");
    let config = r#"
version: 1
project: patches
services:
  source:
    environments:
      dev:
        secrets: [secret]
        exports:
          defaults: {a: {keep: true, drop: 2}, items: [1,2], url: "https://old.test"}
          secret: canary-never-print
  adapter:
    environments:
      dev:
        exports:
          settings: "{{ services.source.exports.defaults }}"
          scalar: 42
        exportsPatch:
          scalar: false
          settings:
            a: {drop: null, count: 3}
            items: [5]
            url: https://new.test
            peer: "{{ services.client.exports.host }}"
            renamed: "{{ services.source.exports.secret }}"
  client:
    environments:
      dev:
        url: "{{ services.adapter.exports.settings.url }}"
        exports: {host: "{{ hostname }}"}
        env:
          CHECK: "{{ services.adapter.exports.settings.peer }}"
          PRIVATE_ALIAS: "{{ services.adapter.exports.settings.renamed }}"
        envJson:
          MAP: "{{ services.adapter.exports.settings.a }}"
          ITEMS: "{{ services.adapter.exports.settings.items }}"
          ORIGINAL: "{{ services.source.exports.defaults }}"
          FLAG: "{{ services.adapter.exports.scalar }}"
"#;
    let args = [
        "start",
        "--dry-run",
        "client=dev",
        "adapter=dev",
        "source=dev",
    ];
    fs::write(&file, config).unwrap();
    let result = run(&args, 0);
    assert!(!result.to_string().contains("canary-never-print"));
    let svc = &result["services"]["client"];
    assert_eq!(svc["url"], "https://new.test");
    let env = &svc["env"];
    assert_eq!(env["CHECK"], "new.test");
    assert_eq!(env["FLAG"], "false");
    assert_eq!(env["ITEMS"], "[5]");
    assert_eq!(env["MAP"], r#"{"count":3,"keep":true}"#);
    assert!(env["ORIGINAL"].as_str().unwrap().contains("old.test"));
    for (from, to, code) in [
        (
            "scalar: false",
            "typo: false",
            "EXPORT_PATCH_TARGET_NOT_FOUND",
        ),
        (
            "settings.peer",
            "settings.a.drop",
            "SERVICE_PROPERTY_UNAVAILABLE",
        ),
        ("settings.url", "settings.peer", "CYCLIC_DEPENDENCY"),
    ] {
        fs::write(&file, config.replace(from, to)).unwrap();
        let res = run(&args, 2);
        assert_eq!(res["error"]["code"], code, "{res}");
        assert!(!res.to_string().contains("canary-never-print"));
    }
}

#[test]
fn renamed_exports_remain_private_in_json_commands_and_diagnostics() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        root.join(".env.keys"),
        "PRIVATE_KEY=canary-export-value\nHIDDEN=do-not-export\n",
    )
    .unwrap();
    fs::write(
        root.join("runtree.yaml"),
        r#"
version: 1
project: privacy
services:
  material:
    environments:
      dev:
        envFiles: [{ path: .env.keys, secret: true }]
        exports: {alias: "{{ env.PRIVATE_KEY }}"}
  app:
    environments:
      local:
        command: 'echo "{{ services.material.exports.alias }}" && sleep 30'
        env: {RENAMED: "{{ services.material.exports.alias }}"}
        envJson: {PUBLIC: {field: "{{ env.RENAMED }}"}}
        links: {test: "https://example.test/{{ env.RENAMED }}"}
tasks:
  show:
    envFrom: app
    command: 'echo "{{ services.material.exports.alias }}"; exit 1'
presets: {dev: {app: local, material: dev}}
defaultPreset: dev
"#,
    )
    .unwrap();
    let private = |args: &[&str], code| {
        let payload = cli_json(root, &state, args, code);
        assert!(
            !payload.to_string().contains("canary-export-value"),
            "{args:?}"
        );
        payload
    };
    for args in [
        &["start", "--dry-run"][..],
        &["start", "--dry-run", "--compact"],
        &["exec", "-s", "app", "--dry-run", "--", "printenv", "PUBLIC"],
        &["exec", "-s", "app", "--", "printenv", "RENAMED"],
        &["run", "show", "--dry-run"],
        &["env", "app"],
        &["start"],
        &["status"],
        &["logs", "app"],
        &["url"],
        &["open", "--list"],
    ] {
        private(args, 0);
    }
    let env = cli_json(root, &state, &["env", "app", "--reveal"], 0);
    assert_eq!(env["variables"]["RENAMED"], "canary-export-value");
    assert!(env["variables"].get("HIDDEN").is_none());
    private(&["run", "show"], 7);
}

#[test]
fn endpoint_queries_encoded_links_and_env_file_errors_protect_classified_values() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let config = r#"
version: 1
project: privacy
services:
  material:
    environments:
      dev:
        url: "https://example.test/api"
        secrets: [PRIVATE_KEY]
        env: {PRIVATE_KEY: "hidden+key"}
        exports: {alias: "{{ env.PRIVATE_KEY }}"}
  app:
    environments:
      dev:
        command: sleep 30
        links:
          inspect:
            url: https://example.test
            query: {display: "{{ services.material.exports.alias }}"}
presets: {dev: {app: dev, material: dev}}
defaultPreset: dev
"#;
    let check_hidden = |args: &[&str], code, expect_marker: bool| {
        let payload = cli_json(root, &state, args, code);
        assert!(
            !payload.to_string().contains("hidden"),
            "{args:?} {payload}"
        );
        if expect_marker {
            assert!(
                payload.to_string().contains("***REDACTED***"),
                "{args:?} {payload}"
            );
        }
    };
    fs::write(root.join("runtree.yaml"), config).unwrap();
    check_hidden(&["start", "--dry-run"], 0, true);
    check_hidden(&["start", "--dry-run", "--compact"], 0, false);
    check_hidden(&["start"], 0, true);
    check_hidden(&["status"], 0, true);
    check_hidden(&["url", "inspect"], 0, true);
    check_hidden(&["open", "--list"], 0, true);
    let required = config.replace(
        "        links:",
        r#"        envFiles: [{path: ".env.{{ services.material.exports.alias }}", required: true}]
        links:"#,
    );
    fs::write(root.join("runtree.yaml"), required).unwrap();
    check_hidden(&["start", "--dry-run"], 2, true);
    check_hidden(&["restart", "app"], 2, true);
}

#[test]
fn log_streams_redact_renamed_secrets_across_pty_writes() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(root.join("runtree.yaml"), r#"
version: 1
project: privacy
services:
  material:
    environments:
      dev:
        secrets: [PRIVATE_KEY]
        env: {PRIVATE_KEY: "canary-stream-value"}
        exports: {alias: "{{ env.PRIVATE_KEY }}"}
  app:
    environments:
      dev:
        env: {RENAMED: "{{ services.material.exports.alias }}"}
        command: 'echo "boot $RENAMED"; printf "split canary-"; sleep 1; echo "stream-value"; printf "later %s" "$RENAMED"'
presets: {dev: {app: dev, material: dev}}
defaultPreset: dev
"#).unwrap();
    for args in [
        &["logs", "app", "--plain", "--follow"][..],
        &["start", "--foreground"],
    ] {
        if args[0] == "logs" {
            let launch = cli_json(root, &state, &["start"], 0);
            let status = cli_json(root, &state, &["status", "--compact", "--logs", "25"], 0);
            for response in [launch, status] {
                let text = response.to_string();
                assert!(
                    !text.contains("canary-") && !text.contains("stream-value"),
                    "{text}"
                );
            }
        }
        let output = Command::new(runtree_bin())
            .current_dir(root)
            .arg("--state-dir")
            .arg(&state)
            .args(args)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{args:?} {output:?}");
        for label in ["boot", "split", "later"] {
            assert!(
                text.contains(&format!("{label} ***REDACTED***")),
                "{args:?} {text}"
            );
        }
        assert!(
            !text.contains("canary-") && !text.contains("stream-value"),
            "{text}"
        );
        cli_json(root, &state, &["stop", "--all"], 0);
    }
}

#[test]
fn incomplete_selections_report_all_required_providers_before_side_effects() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        root.join("runtree.yaml"),
        r#"
version: 1
project: explicit
services:
  app:
    environments:
      dev:
        command: touch started
        envCommand: touch fetched
        dependsOn: [cache]
        envFiles: [".env.{{ services.api.environment }}"]
        env: {REGION: "{{ services.settings.exports.region }}"}
        ready: {command: "true", envFrom: probe}
        beforeStart: [setup]
        verify:
          check: {command: "echo {{ services.verify.environment }}"}
  cache: &one {environments: {local: {command: sleep 10}}}
  api: {environments: {dev: {command: sleep 10}, remote: {url: https://example.test}}}
  settings: {environments: {local: {exports: {region: local}}}}
  probe: *one
  verify: *one
  task: *one
  other: {environments: {dev: {command: sleep 10, dependsOn: [cache]}}}
tasks:
  setup: {command: touch setup, envFrom: task}
"#,
    )
    .unwrap();
    for args in [
        &["start", "app=dev", "other=dev"][..],
        &["explain", "app=dev", "other=dev"],
        &[
            "start",
            "--dry-run",
            "--allow-missing-env",
            "other=dev",
            "app=dev",
        ],
    ] {
        let err = cli_json(root, &state, args, 2);
        assert_eq!(err["error"]["code"], "INCOMPLETE_SELECTION", "{err}");
        let missing = &err["error"]["details"]["missing"];
        assert_eq!(missing.as_object().unwrap().len(), 6);
        assert_eq!(
            missing["cache"]["requiredBy"],
            serde_json::json!(["app=dev", "other=dev"])
        );
        assert_eq!(
            missing["api"]["available"],
            serde_json::json!(["dev", "remote"])
        );
        for id in ["probe", "verify", "task", "settings"] {
            assert_eq!(missing[id]["requiredBy"][0], "app=dev");
        }
    }
    let plan = cli_json(
        root,
        &state,
        &[
            "--select",
            "settings=local",
            "explain",
            "app=dev",
            "probe=local",
            "cache=local",
            "task=local",
            "api=remote",
            "--select",
            "verify=local",
        ],
        0,
    );
    let app = &plan["services"]["app"];
    assert_eq!(app["waitsFor"], serde_json::json!(["cache"]));
    assert_eq!(
        app["readsFrom"],
        serde_json::json!(["api", "probe", "settings", "task", "verify"])
    );
    assert_eq!(app["exportInputs"], serde_json::json!(["settings"]));
    assert_eq!(plan["services"]["settings"]["ownership"], "configuration");
    assert_eq!(plan["services"]["api"]["ownership"], "remote");
    assert!(!plan.to_string().contains("example.test"));
    for marker in ["started", "fetched", "setup"] {
        assert!(!root.join(marker).exists());
    }
    assert_eq!(
        cli_json(root, &state, &["daemon", "status"], 0)["running"],
        false
    );
}

#[test]
fn validate_all_project_presets_but_skip_stale_personal_selections() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let path = root.join("runtree.yaml");
    let config = r#"
version: 1
project: presets
services:
  app:
    environments:
      dev: {command: sleep 30}
      remote: {url: https://example.test}
  db:
    environments:
      test:
        envFiles: [{path: .env.test, required: true}]
        exports: {connection: "${URL:?Required}"}
presets:
  ui: {app: remote}
  full: {app: dev, db: test}
defaultPreset: ui
"#;
    let run = |args: &[&str], code| cli_json(root, &state, args, code);
    fs::write(&path, config).unwrap();
    run(&["start", "app=dev", "--save-preset", "mine"], 0);
    run(&["stop", "-p", "mine"], 0);
    let changed = config.replace("command: sleep 30", "command: sleep 30, dependsOn: [db]");
    fs::write(&path, changed.replace("app: dev, db: test", "app: dev")).unwrap();
    let err = run(&["start", "--dry-run"], 2);
    assert_eq!(err["error"]["code"], "INCOMPLETE_PRESET");
    assert_eq!(err["error"]["details"]["preset"], "full");
    assert_eq!(
        err["error"]["details"]["missing"]["db"]["requiredBy"][0],
        "app=dev"
    );
    fs::write(&path, &changed).unwrap();
    let ui = run(&["start", "--dry-run"], 0);
    assert_eq!(ui["selections"], serde_json::json!({"app": "remote"}));
    assert!(ui["userConfigWarnings"].to_string().contains("mine"));
    assert_eq!(
        run(&["start", "-p", "mine"], 3)["error"]["code"],
        "PRESET_NOT_FOUND"
    );
    fs::write(&path, config).unwrap();
    assert_eq!(
        run(&["start", "-p", "mine", "--dry-run"], 0)["selections"]["app"],
        "dev"
    );
}

#[test]
fn live_tasks_watch_recover_share_schedule_and_stop_with_their_consumers() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir_all(repo.join("input/nested")).unwrap();
    let source = repo.join("input/nested/item");
    fs::write(&source, "initial").unwrap();
    fs::write(repo.join("manifest"), "initial").unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: triggers
contexts: {channel: {first: {values: {dest: output}}}}
services:
  app:
    environments:
      dev: {command: sleep 40, prepare: [sync, refresh, alert], bind: {channel: first}}
  extra:
    environments:
      dev: {exports: {value: choice}, bind: {channel: first}}
tasks:
  sync:
    scope: worktree
    secrets: [SYNC_TOKEN]
    env: { SYNC_TOKEN: "hidden-test-value" }
    watch: {paths: [input], debounce: 80ms}
    check: cmp -s input/nested/item {{ contexts.channel.values.dest }} || exit 1
    command: |
      test ! -f blocked || { echo "blocked TOKEN=$SYNC_TOKEN"; exit 3; }
      mkdir exclusive || { touch overlap; exit 1; }
      trap 'rmdir exclusive' EXIT
      sleep 0.1
      cp input/nested/item {{ contexts.channel.values.dest }}
      echo ran >> log
  refresh:
    scope: worktree
    interval: 200ms
    command: echo {{ contexts.channel.name }} >> ticks
  alert:
    scope: worktree
    watch: {paths: manifest, notifyOnly: true}
    check: cmp -s manifest baseline || exit 1
    command: cp manifest baseline
"#,
    )
    .unwrap();
    let run = |args: &[&str]| cli_json(repo, &state, args, 0);
    let status = || run(&["status", "--active", "--compact"])["deployments"][0]["tasks"].clone();
    let read = |file: &str| fs::read_to_string(repo.join(file)).unwrap_or_default();
    let wait = |test: &dyn Fn() -> bool| {
        let start = std::time::Instant::now();
        while !test() {
            assert!(start.elapsed().as_secs() < 6, "{}", status());
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
    };
    let a = run(&["start", "app=dev"]);
    let b = run(&["start", "app=dev", "extra=dev"]);
    assert_eq!(status()["sync"]["owners"], 2);
    assert_eq!(status()["refresh"]["scheduled"], true);
    fs::write(repo.join("blocked"), "").unwrap();
    fs::write(&source, "blocked").unwrap();
    wait(&|| status()["sync"]["status"] == "failed");
    assert_eq!(status()["sync"]["failurePhase"], "execution");
    let failure = &status()["sync"]["failure"];
    assert_eq!(failure["details"]["processExitCode"], 3);
    assert_eq!(failure["details"]["output"], "blocked TOKEN=***REDACTED***");
    fs::remove_file(repo.join("blocked")).unwrap();
    fs::write(repo.join("next"), "changed").unwrap();
    fs::rename(repo.join("next"), repo.join("manifest")).unwrap();
    for i in 0..15 {
        fs::write(&source, i.to_string()).unwrap();
    }
    wait(&|| read("output") == "14" && read("ticks").lines().count() > 2);
    assert!(read("ticks").lines().all(|line| line == "first"));
    wait(&|| status()["alert"]["status"] == "pending");
    assert!(status()["sync"].get("failure").is_none());
    assert_eq!(read("baseline"), "initial");
    assert_eq!(read("log").lines().count(), 2);
    run(&["stop", "--id", a["id"].as_str().unwrap()]);
    assert_eq!(status()["sync"]["owners"], 1);
    fs::write(&source, "survived").unwrap();
    wait(&|| read("output") == "survived");
    assert!(!repo.join("overlap").exists());
    fs::remove_file(repo.join("runtree.yaml")).unwrap();
    run(&["stop", "--id", b["id"].as_str().unwrap()]);
    let ticks = read("ticks");
    fs::write(&source, "stopped").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(700));
    assert_eq!(read("output"), "survived");
    assert_eq!(read("ticks"), ticks);
}

#[test]
fn task_edits_preflight_shared_owners_and_swap_only_after_success() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    init_preparation_repo(repo);
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let config = repo.join("runtree.yaml");
    let original = r#"
version: 1
project: reconcile
services:
  app:
    environments:
      dev: {command: sleep 50, prepare: [first, sync]}
  extra:
    environments:
      dev: {exports: {value: another}}
tasks:
  first: {command: touch evaluated}
  sync:
    scope: worktree
    check: test -f output && cmp -s original output
    watch: [original]
    command: |
      if test -f delay; then touch running; sleep 0.6; touch finished; fi
      cp original output
"#;
    let edited = original
        .replace("original", "updated")
        .replace(
            "cp updated",
            "test ! -f running || test -f finished || exit 8\n      cp updated",
        )
        .replace(
            "watch: [updated]",
            "watch: [updated]\n    env: {API_TOKEN: secret-marker-9032}",
        );
    let run = |args: &[&str], code| cli_json(repo, &state, args, code);
    let start = |code| run(&["start", "app=dev", "--compact"], code);
    let wait = |name: &str, value: &str| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
        while fs::read_to_string(repo.join(name)).ok().as_deref() != Some(value) {
            assert!(
                std::time::Instant::now() < deadline,
                "waiting for {name}={value}"
            );
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    };
    fs::write(&config, original).unwrap();
    fs::write(repo.join("original"), "one").unwrap();
    fs::write(repo.join("updated"), "new").unwrap();
    let a = start(0);
    let b = run(&["start", "app=dev", "extra=dev"], 0);
    fs::remove_file(repo.join("evaluated")).unwrap();
    fs::write(&config, &edited).unwrap();
    let conflict = start(5);
    assert_eq!(conflict["error"]["code"], "TASK_CONFIG_CHANGED");
    assert!(!conflict.to_string().contains("secret-marker"));
    let details = &conflict["error"]["details"];
    let owners = details["owners"].as_array().unwrap();
    assert!(owners.contains(&a["id"]) && owners.contains(&b["id"]));
    for field in ["check.command", "command", "watch.paths", "env"] {
        assert!(
            details["changedFields"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!(field))
        );
    }
    assert!(!repo.join("evaluated").exists());
    run(&["stop", "--id", b["id"].as_str().unwrap()], 0);
    run(&["wt", "setup", "app=dev"], 5);
    assert!(!repo.join("evaluated").exists());
    fs::write(
        &config,
        edited.replace("test -f output && cmp -s updated output", "exit 2"),
    )
    .unwrap();
    assert_eq!(start(7)["error"]["code"], "TASK_CHECK_FAILED");
    // A second watch fails to open *after* the replacement has been staged.
    // Reused services skip the hook, so this fails at subscription commit.
    let bad_watch = edited.replace(
        "prepare: [first, sync]",
        "prepare: [first, sync], afterReady: [zzz]",
    );
    fs::write(
        &config,
        format!("{bad_watch}\n  zzz: {{dir: absent, command: 'true', watch: [input]}}\n"),
    )
    .unwrap();
    assert_eq!(start(1)["error"]["code"], "TASK_WATCH_FAILED");
    wait("output", "new");
    fs::write(repo.join("original"), "old still works").unwrap();
    wait("output", "old still works");
    fs::write(repo.join("delay"), "").unwrap();
    fs::write(repo.join("original"), "in flight").unwrap();
    wait("running", "");
    fs::write(&config, edited).unwrap();
    let same = start(0);
    assert_eq!(same["id"], a["id"]);
    assert!(a["services"]["app"]["pid"].is_number());
    assert_eq!(same["services"]["app"]["pid"], a["services"]["app"]["pid"]);
    wait("output", "new");
    fs::write(repo.join("updated"), "replaced").unwrap();
    wait("output", "replaced");
    run(&["stop", "--id", a["id"].as_str().unwrap()], 0);
}

#[test]
fn targeted_restart_preflights_shared_after_ready_tasks_before_stopping_service() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    init_preparation_repo(repo);
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let config = repo.join("runtree.yaml");
    let base = r#"
version: 1
project: restart-preflight
contexts: {channel: {first: {values: {label: original}}}}
tasks:
  watch_after:
    scope: worktree
    watch: [watched]
    command: "echo {{ contexts.channel.values.label }}"
services:
  app:
    environments:
      dev:
        bind: {channel: first}
        command: "sleep 60"
        afterReady: [watch_after]
  extra:
    environments:
      dev:
        exports: {flag: "1"}
"#;
    fs::write(repo.join("watched"), "v1").unwrap();
    fs::write(&config, base).unwrap();
    let run = |args: &[&str], code| cli_json(repo, &state, args, code);

    let a = run(&["start", "app=dev", "--compact"], 0);
    let b = run(&["start", "app=dev", "extra=dev", "--compact"], 0);
    let pid_before = a["services"]["app"]["pid"].as_u64().unwrap();

    // Mutate the shared afterReady subscription so a targeted restart conflicts with run `b`.
    fs::write(&config, base.replace("label: original", "label: changed")).unwrap();
    let conflict = run(&["restart", "app", "--id", a["id"].as_str().unwrap()], 5);
    assert_eq!(conflict["error"]["code"], "TASK_CONFIG_CHANGED");

    let status = run(
        &["status", "--id", a["id"].as_str().unwrap(), "--compact"],
        0,
    );
    assert_eq!(
        status["deployments"][0]["services"]["app"]["pid"]
            .as_u64()
            .unwrap(),
        pid_before,
        "conflicting targeted restart must not stop or replace the running service"
    );

    run(&["stop", "--id", b["id"].as_str().unwrap()], 0);
    run(&["stop", "--id", a["id"].as_str().unwrap()], 0);
}

fn init_preparation_repo(repo: &Path) {
    run_git(repo, &["init", "-b", "main"]);
    run_git(
        repo,
        &[
            "-c",
            "user.name=Dev",
            "-c",
            "user.email=d@example.org",
            "commit",
            "--allow-empty",
            "-m",
            "fixture",
        ],
    );
}

#[test]
fn selected_preparation_serializes_checks_before_env_files_without_history() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    init_preparation_repo(repo);
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: preparation
tasks:
  materialize:
    scope: worktree
    check: "echo observed >> checks; test -f generated"
    command: "echo ran >> log; sleep 0.2; echo INPUT=ready > generated"
  dangerous: {command: touch unexpected, confirm: true}
services:
  app:
    environments:
      local:
        prepare: [materialize]
        envFiles: [{path: generated, required: true}]
        command: sleep 40
        ready: {command: 'test "$INPUT" = ready'}
      protected: {prepare: [dangerous], command: sleep 40}
  second:
    environments:
      dev: {prepare: [materialize], exports: {label: test}}
"#,
    )
    .unwrap();
    let run = |args: &[&str], code| cli_json(repo, &state, args, code);
    run(&["wt", "setup", "app=protected"], 4);
    let protected = run(&["wt", "setup", "app=protected", "--dry-run"], 0);
    let suggestion = protected["nextActions"][0].as_str().unwrap();
    assert!(suggestion.contains("app=protected") && !suggestion.contains("--yes"));
    let files = run(&["wt", "setup", "--dry-run"], 0);
    assert!(
        files["nextActions"][0]
            .as_str()
            .unwrap()
            .starts_with("runtree start -i ")
    );
    let dry = run(&["wt", "setup", "app=local", "second=dev", "--dry-run"], 0);
    assert!(
        dry["nextActions"][0]
            .as_str()
            .unwrap()
            .contains("app=local second=dev")
    );
    assert_eq!(dry["prepare"].as_array().unwrap().len(), 1);
    assert!(!repo.join("checks").exists() && !repo.join("unexpected").exists());
    std::thread::scope(|s| {
        s.spawn(|| run(&["wt", "setup", "app=local"], 0));
        s.spawn(|| run(&["wt", "setup", "second=dev"], 0));
    });
    assert_eq!(fs::read_to_string(repo.join("log")).unwrap(), "ran\n");
    assert_eq!(
        fs::read_to_string(repo.join("checks"))
            .unwrap()
            .lines()
            .count(),
        3
    );
    let clean_state = repo.join("empty");
    let _guard2 = DaemonGuard::for_state_dir(&clean_state);
    let fresh = cli_json(repo, &clean_state, &["wt", "setup", "app=local"], 0);
    assert_eq!(fresh["prepare"][0]["status"], "skipped");
    fs::remove_file(repo.join("generated")).unwrap();
    let start = run(&["start", "app=local", "second=dev", "--compact"], 0);
    assert_eq!(start["tasks"]["materialize"]["status"], "completed");
    assert_eq!(fs::read_to_string(repo.join("log")).unwrap(), "ran\nran\n");
    run(&["stop", "--id", start["id"].as_str().unwrap()], 0);
}

#[test]
fn task_checks_observe_external_changes_and_recheck_only_once() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: checks
services: {app: {environments: {dev: {command: sleep 40}}}}
presets: {dev: {app: dev}}
defaultPreset: dev
tasks:
  materialize:
    check:
      command: |
        test -f supplied && exit 3
        exit 8
      skipOn: [3]
      runOn: [8]
    command: touch supplied
  broken: {check: "exit 2", command: touch unexpected}
  timeout: {check: {command: "echo checking; sleep 5", timeout: 300ms}, command: touch unexpected}
  slow:
    secrets: [SLOW_TOKEN]
    env: { SLOW_TOKEN: "hidden-test-value" }
    command: "echo waiting TOKEN=$SLOW_TOKEN >&2; sleep 5"
    timeout: 300ms
  signal: {command: "echo interrupted; kill -TERM $$"}
  unsatisfied: {check: "echo still-missing >&2; exit 1", command: echo trial >> attempts}
  posterror: {check: "test ! -f changed || exit 8; exit 1", command: touch changed}
  badwork: {command: "echo wrong >&2; exit 8"}
  verbose:
    secrets: [VERBOSE_TOKEN]
    env: { VERBOSE_TOKEN: "private-value" }
    command: |
      head -c 2200000 /dev/zero | tr '\000' x
      echo last-stdout
      printf '\033[31mlast-stderr\033[0m TOKEN=%s\n' "$VERBOSE_TOKEN" >&2
      exit 22
"#,
    )
    .unwrap();
    let run = |task: &str, code| cli_json(repo, &state, &["run", task], code);
    fs::write(repo.join("supplied"), "external").unwrap();
    assert_eq!(run("materialize", 0)["status"], "skipped");
    fs::remove_file(repo.join("supplied")).unwrap();
    assert_eq!(run("materialize", 0)["status"], "completed");
    for task in ["broken", "timeout"] {
        let failed = run(task, 7);
        if task == "timeout" {
            assert!(
                failed["error"]["details"]["output"]
                    .as_str()
                    .unwrap()
                    .contains("checking")
            );
        }
        assert_eq!(failed["error"]["code"], "TASK_CHECK_FAILED");
        assert_eq!(failed["error"]["details"]["phase"], "check");
        assert_eq!(
            failed["error"]["details"]["field"],
            format!("tasks.{task}.check")
        );
    }
    let post = run("posterror", 7);
    let timeout = run("slow", 6);
    assert_eq!(timeout["error"]["code"], "TASK_TIMEOUT");
    assert!(
        timeout["error"]["details"]["output"]
            .as_str()
            .unwrap()
            .contains("waiting TOKEN=***REDACTED***")
    );
    let signal = run("signal", 7);
    assert_eq!(signal["error"]["details"]["output"], "interrupted");
    assert!(signal["error"]["details"]["processExitCode"].is_null());
    assert_eq!(post["error"]["details"]["phase"], "validation");
    assert_eq!(post["error"]["details"]["processExitCode"], 8);
    assert_eq!(run("badwork", 7)["error"]["details"]["phase"], "execution");
    let verbose = run("verbose", 7);
    let details = &verbose["error"]["details"];
    assert_eq!(details["outputTruncated"], true);
    let text = details["output"].as_str().unwrap();
    assert!(text.len() <= 8192 && text.contains("last-stdout\nlast-stderr"));
    assert!(!text.contains("private-value") && !text.contains('\x1b'));
    assert!(!repo.join("unexpected").exists());
    let failed = run("unsatisfied", 7);
    assert_eq!(failed["error"]["code"], "TASK_VALIDATION_FAILED");
    assert_eq!(failed["error"]["details"]["output"], "still-missing");
    assert_eq!(failed["error"]["details"]["processExitCode"], 1);
    assert_eq!(
        fs::read_to_string(repo.join("attempts")).unwrap(),
        "trial\n"
    );
}

#[test]
fn scopes_follow_run_checkout_and_repository_with_last_owner_cleanup() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let linked = tmp.path().join("linked");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: scopes
contexts: {channel: {first: {}, second: {}}}
services:
  app:
    environments:
      a: {command: sleep 40, bind: {channel: first}, ports: [stream]}
      b: {command: sleep 40, bind: {channel: second}, ports: [stream]}
  builder:
    environments:
      dev: {command: sleep 40, scope: worktree, ports: [rpc]}
  tunnel:
    environments:
      dev: {command: sleep 40, scope: repository}
      same: {command: sleep 40, scope: repository, env: {NAME: "{{ contexts.channel.name }}"}}
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(
        &repo,
        &[
            "-c",
            "user.name=Dev",
            "-c",
            "user.email=d@example.org",
            "commit",
            "-m",
            "fixture",
        ],
    );
    run_git(
        &repo,
        &["worktree", "add", "--detach", linked.to_str().unwrap()],
    );
    let start = |dir: &Path, app: &str| {
        cli_json(dir, &state, &["start", app, "builder=dev", "tunnel=dev"], 0)
    };
    let a = start(&repo, "app=a");
    let b = start(&repo, "app=b");
    let c = start(&linked, "app=a");
    let d = start(&linked, "app=b");
    let pid = |v: &Value, id: &str| v["services"][id]["pid"].as_u64().unwrap();
    let runs = [&a, &b, &c, &d];
    for (i, run) in runs.iter().enumerate() {
        let port = |v: &Value| v["services"]["app"]["ports"]["stream"].as_u64().unwrap();
        for other in &runs[..i] {
            assert_ne!(run["id"], other["id"]);
            assert_ne!(pid(run, "app"), pid(other, "app"));
            assert_ne!(port(run), port(other));
        }
    }
    assert_eq!(pid(&c, "builder"), pid(&d, "builder"));
    assert_eq!(pid(&a, "builder"), pid(&b, "builder"));
    assert_ne!(pid(&a, "builder"), pid(&c, "builder"));
    assert_eq!(pid(&a, "tunnel"), pid(&c, "tunnel"));
    assert_eq!(pid(&a, "tunnel"), pid(&d, "tunnel"));
    // Sharing depends on the resolved launch, even when a context is the only difference.
    let e = cli_json(&repo, &state, &["start", "app=a", "tunnel=same"], 0);
    let conflict = cli_json(&linked, &state, &["start", "app=b", "tunnel=same"], 5);
    assert_eq!(conflict["error"]["code"], "SERVICE_CONFIG_CHANGED");
    let f = cli_json(&linked, &state, &["start", "app=a", "tunnel=same"], 0);
    assert_eq!(pid(&e, "tunnel"), pid(&f, "tunnel"));
    let stop = |dir: &Path, v: &Value| {
        cli_json(
            dir,
            &state,
            &["stop", "--force", "--id", v["id"].as_str().unwrap()],
            0,
        )
    };
    assert_eq!(
        stop(&repo, &a)["services"]["builder"]["action"],
        "kept-shared"
    );
    assert_eq!(stop(&repo, &b)["services"]["builder"]["action"], "stopped");
    assert_eq!(
        stop(&linked, &d)["services"]["builder"]["action"],
        "kept-shared"
    );
    assert_eq!(stop(&linked, &c)["services"]["tunnel"]["action"], "stopped");
    assert_eq!(
        stop(&repo, &e)["services"]["tunnel"]["action"],
        "kept-shared"
    );
    assert_eq!(stop(&linked, &f)["services"]["tunnel"]["action"], "stopped");
}

#[test]
fn contexts_do_not_transfer_ownership_of_external_listeners() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let linked = tmp.path().join("linked");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir(&repo).unwrap();
    init_preparation_repo(&repo);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    run_git(
        &repo,
        &["worktree", "add", "--detach", linked.to_str().unwrap()],
    );
    let config = r#"
version: 1
project: reuse
contexts: {channel: {first: {}}}
services:
  device:
    environments:
      one:
        bind: {channel: first}
        command: exit 1
        scope: repository
        reuseExternal: {port: PORT, matchCwd: false}
        ready: {command: 'test "{{ contexts.channel.name }}" = first'}
"#
    .replace("PORT", &address.port().to_string());
    let roots = [&repo, &linked];
    let runs = roots.map(|dir| {
        fs::write(dir.join("runtree.yaml"), &config).unwrap();
        let run = cli_json(dir, &state, &["start", "device=one"], 0);
        assert_eq!(run["services"]["device"]["ownership"], "external");
        run
    });
    for (dir, run) in roots.into_iter().zip(runs) {
        let stopped = cli_json(
            dir,
            &state,
            &["stop", "--id", run["id"].as_str().unwrap(), "--force"],
            0,
        );
        assert_eq!(stopped["services"]["device"]["action"], "kept-external");
        std::net::TcpStream::connect(address).unwrap();
    }
}

#[test]
fn concurrent_combinations_keep_distinct_runners_and_exact_shared_owners() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let config = r#"
version: 1
project: combos
services:
  app:
    environments:
      local:
        command: sleep 40
        dependsOn: [cache]
        env: {SOURCE: "{{ services.api.origin }}", LABEL: "{{ services.data.exports.name }}"}
  cache:
    environments:
      local: {scope: repository, command: sleep 40}
  data:
    environments:
      test: {exports: {name: sample}}
  api:
    environments:
      stage:
        url: "https://stage.example.test/api"
        envCommand: { command: 'echo "CHECK_PATH=ok"', sensitive: false }
        links: {check: "{{ origin }}/{{ env.CHECK_PATH }}"}
        prerequisites: {session: {command: "true"}}
      prod: {url: "https://prod.example.test", confirm: true}
presets:
  ui: {app: local, api: stage, cache: local, data: test}
defaultPreset: ui
"#;
    fs::write(repo.join("runtree.yaml"), config).unwrap();
    let run = |args: &[&str], exit| cli_json(repo, &state, args, exit);
    let doctor = run(&["doctor", "--services", "--select", "api=stage"], 0);
    assert_eq!(doctor["checks"]["prerequisites"][0]["id"], "api.session");
    let other = run(&["doctor", "--services", "--select", "api=prod"], 0);
    assert!(
        other["checks"]["prerequisites"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    for args in [
        &["start", "-p", "ui", "api=prod"][..],
        &["explain", "-p", "ui", "api=prod"],
        &["start", "-p", "ui", "--select", "api=stage", "-i"],
        &["doctor", "-p", "ui", "--select", "api=stage"],
        &["start", "app=local", "--select", "app=local"],
        &["--select", "api=prod", "start", "--select", "api=stage"],
        &["-p", "ui", "start", "-p", "ui"],
        &["--id", "one", "stop", "--id", "two"],
        &["--select", "api=stage", "stop", "--all"],
    ] {
        assert_eq!(run(args, 2)["error"]["code"], "SELECTION_CONFLICT");
    }
    let combined = run(
        &[
            "--select",
            "api=prod",
            "start",
            "--select",
            "data=test",
            "--dry-run",
        ],
        0,
    );
    assert_eq!(
        combined["selections"],
        serde_json::json!({"api":"prod","data":"test"})
    );
    assert_eq!(combined["confirmRequired"], true);
    for arg in ["cache", "app=", "=local", "cache=local=other"] {
        assert_eq!(
            run(&["start", arg], 2)["error"]["code"],
            "INVALID_SELECTION"
        );
    }
    let prod = |args: &[&str], code| {
        let mut start = vec!["start", "app=local", "api=prod", "cache=local", "data=test"];
        start.extend_from_slice(args);
        run(&start, code)
    };
    assert_eq!(prod(&[], 4)["error"]["details"]["protected"][0], "api=prod");
    let first = run(&["start", "--compact"], 0);
    let plan = run(&["explain"], 0);
    assert_eq!(plan["id"], first["id"]);
    assert_eq!(plan["services"]["cache"]["ownership"], "shared");
    assert_eq!(run(&["explain", "-p", "ui"], 0), plan);
    let second = prod(&["-y", "--compact"], 0);
    let a = first["id"].as_str().unwrap();
    let b = second["id"].as_str().unwrap();
    assert_ne!(a, b);
    let services = &second["services"];
    assert_ne!(first["services"]["app"]["pid"], services["app"]["pid"]);
    assert_eq!(first["services"]["cache"]["pid"], services["cache"]["pid"]);
    assert_eq!(services["cache"]["ownership"], "shared");
    assert_eq!(services["api"]["ownership"], "remote");
    assert_eq!(services["data"]["ownership"], "configuration");
    let same = run(
        &[
            "start",
            "api=prod",
            "app=local",
            "data=test",
            "cache=local",
            "--compact",
            "--no-external-reuse",
            "-y",
        ],
        0,
    );
    assert_eq!(same["id"], b);
    assert_eq!(same["services"]["app"]["pid"], services["app"]["pid"]);
    assert_eq!(run(&["status", "--active"], 0)["activeDeploymentCount"], 2);
    assert_eq!(run(&["stop"], 5)["error"]["code"], "AMBIGUOUS_RUN");
    assert_eq!(
        run(&["env", "app", "--id", b], 0)["variables"]["SOURCE"],
        "https://prod.example.test"
    );
    assert_eq!(
        run(&["restart", "api", "--id", b, "-y"], 5)["error"]["code"],
        "SERVICE_NOT_MANAGED"
    );
    run(&["stop", "--id", a], 0);
    assert_eq!(
        run(&["status", "--id", b, "--compact"], 0)["deployments"][0]["services"]["cache"]["pid"],
        services["cache"]["pid"]
    );
    fs::write(
        repo.join("runtree.yaml"),
        config.replace("sleep 40", "sleep 30"),
    )
    .unwrap();
    assert_eq!(
        prod(&["--dry-run"], 5)["error"]["code"],
        "SERVICE_CONFIG_CHANGED"
    );
    assert_eq!(prod(&["-y"], 5)["error"]["code"], "SERVICE_CONFIG_CHANGED");
    let changed = config
        .replace(
            "cache: local, data: test",
            "cache: local, data: test, extra: local",
        )
        .replace("dependsOn: [cache]", "dependsOn: [cache, extra]")
        .replace(
            "  cache:\n",
            "  extra:\n    environments: {local: {command: sleep 40}}\n  cache:\n",
        );
    fs::write(repo.join("runtree.yaml"), changed).unwrap();
    let recorded = run(&["status", "--id", b, "--compact"], 0);
    assert_eq!(recorded["deployments"][0]["id"], b);
    assert_eq!(
        recorded["deployments"][0]["selections"],
        second["selections"]
    );
    assert_eq!(
        run(&["restart", "--id", b, "-y"], 5)["error"]["code"],
        "RUN_CONFIG_CHANGED"
    );
    let first_logs = run(&["logs", "app", "--id", b], 0);
    assert_eq!(first_logs["runId"], b);
    assert_eq!(first_logs["service"], "app");
    fs::write(repo.join("runtree.yaml"), "invalid: [").unwrap();
    let second_logs = run(&["logs", "app", "--id", b], 0);
    assert_eq!(second_logs["runId"], b);
    assert_eq!(second_logs["service"], "app");
    assert_eq!(
        run(&["status", "--id", b, "--compact"], 0)["deployments"][0]["services"]["app"]["pid"],
        services["app"]["pid"]
    );
    run(&["stop", "app", "--id", b], 0);
    assert_eq!(
        run(&["status", "--id", b, "--compact"], 0)["deployments"][0]["services"]["cache"]["pid"],
        services["cache"]["pid"]
    );
    run(&["stop", "--id", b], 0);
    assert_eq!(run(&["daemon", "status"], 0)["daemon"]["paneCount"], 0);
    fs::write(repo.join("runtree.yaml"), config).unwrap();
    let remote = run(&["start", "api=stage", "--save-preset", "personal-api"], 0);
    let url = run(&["url", "api", "--id", remote["id"].as_str().unwrap()], 0);
    assert_eq!(url["origin"], "https://stage.example.test");
    assert_eq!(url["url"], "https://stage.example.test/api");
    assert_eq!(
        run(&["url", "check"], 0)["url"],
        "https://stage.example.test/ok"
    );
    assert_eq!(run(&["start", "-p", "personal-api"], 0)["id"], remote["id"]);
    assert_eq!(
        run(&["start", "--save-preset", "personal-api"], 5)["error"]["code"],
        "PRESET_EXISTS"
    );
    assert_eq!(
        fs::read_to_string(repo.join("runtree.yaml")).unwrap(),
        config
    );
    run(&["init", "--agents-only", "--yes"], 0);
    let guide = fs::read_to_string(repo.join(".agents/skills/runtree/SKILL.md")).unwrap();
    assert!(!guide.contains("personal-api"));
    assert!(guide.contains("runtree start -p ui"));
    assert_eq!(
        run(&["status", "--active", "--compact"], 0)["deployments"][0]["id"],
        remote["id"]
    );
    run(&["stop", "--all"], 0);
    assert_eq!(run(&["status", "--active"], 0)["activeDeploymentCount"], 0);
}

#[test]
fn preset_free_checkout_supports_machine_checks_and_explicit_runs() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    run_git(repo, &["init", "-b", "main"]);
    run_git(
        repo,
        &[
            "-c",
            "user.name=Dev",
            "-c",
            "user.email=dev@example.com",
            "commit",
            "--allow-empty",
            "-m",
            "fixture",
        ],
    );
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(repo.join("settings.example"), "CHECK=ok\n").unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: choices
services:
  app:
    environments:
      local: {command: sleep 30, envFiles: [settings], dependsOn: [store]}
      other: {command: never-installed}
  store:
    environments:
      test: {url: "https://example.test"}
"#,
    )
    .unwrap();
    let run = |args: &[&str], code| cli_json(repo, &state, args, code);
    assert_eq!(run(&["doctor"], 0)["healthy"], true);
    assert_eq!(run(&["doctor", "--compact"], 0)["healthy"], true);
    assert_eq!(
        run(&["status", "--compact"], 0)["idleWorktrees"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    for args in [&["start"][..], &["explain"], &["doctor", "--services"]] {
        assert_eq!(run(args, 2)["error"]["code"], "SELECTION_REQUIRED");
    }
    run(&["wt", "setup", "--from-example"], 0);
    assert_eq!(
        fs::read_to_string(repo.join("settings")).unwrap(),
        "CHECK=ok\n"
    );
    let checks = run(
        &["doctor", "--services", "--select", "store=test,app=local"],
        0,
    );
    assert_eq!(checks["checks"]["services"].as_array().unwrap().len(), 1);
    let plan = run(&["explain", "app=local", "store=test"], 0);
    let live = run(&["start", "store=test", "app=local", "--compact"], 0);
    assert_eq!(live["id"], plan["id"]);
    assert_eq!(
        run(&["status", "--compact"], 0)["deployments"][0]["id"],
        live["id"]
    );
    run(&["stop", "--id", live["id"].as_str().unwrap()], 0);
}

#[test]
fn named_ports_never_gain_priority_by_name() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    for expr in ["port", "services.app.port", "services.app.ports.default"] {
        fs::write(
            repo.join("runtree.yaml"),
            format!(
                r#"
version: 1
project: multiple
services:
  app:
    environments:
      local:
        command: sleep 30
        ports: [main, default, app]
        env: {{ ENDPOINT: "{{{{ {expr} }}}}" }}
"#
            ),
        )
        .unwrap();
        if expr.ends_with("port") {
            let dry = cli_json(repo, &state, &["start", "app=local", "--dry-run"], 2);
            assert_eq!(dry["error"]["code"], "SERVICE_PROPERTY_UNAVAILABLE");
        } else {
            let live = cli_json(repo, &state, &["start", "app=local", "--compact"], 0);
            let app = &live["services"]["app"];
            assert!(app["port"].is_null());
            assert_eq!(app["ports"].as_object().unwrap().len(), 3);
            let env = cli_json(
                repo,
                &state,
                &["env", "app", "--id", live["id"].as_str().unwrap()],
                0,
            );
            assert_eq!(
                env["variables"]["ENDPOINT"],
                app["ports"]["default"].to_string()
            );
        }
    }
}

#[test]
fn shared_proxy_route_is_stable_across_consumers_and_rejects_rebinding() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    install_loopback_server(repo);
    let config = r#"
version: 1
project: shared
routing: {port: PROXY_PORT}
services:
  server:
    environments:
      dev:
        scope: repository
        command: "python3 loopback.py {{ port }}"
        route: {subdomain: api}
        ready: {http: "{{ internalUrl }}", timeout: 5s}
        env: {LABEL: stable}
  app:
    environments:
      dev:
        command: sleep 40
        env: {API: "{{ services.server.origin }}"}
presets: {full: {app: dev, server: dev}}
defaultPreset: full
"#
    .replace("PROXY_PORT", &free_port().to_string());
    let path = repo.join("runtree.yaml");
    fs::write(&path, &config).unwrap();
    let run = |args: &[&str], exit| cli_json(repo, &state, args, exit);
    let single = run(&["start", "server=dev", "--compact"], 0);
    let full = run(&["start", "--compact"], 0);
    assert!(
        single["services"]["server"]["url"]
            .as_str()
            .unwrap()
            .starts_with("http://dev.api.shared.localhost:")
    );
    assert_eq!(
        single["services"]["server"]["pid"],
        full["services"]["server"]["pid"]
    );
    assert_eq!(
        single["services"]["server"]["url"],
        full["services"]["server"]["url"]
    );
    fs::write(&path, config.replace("LABEL: stable", "LABEL: changed")).unwrap();
    let id = single["id"].as_str().unwrap();
    assert_eq!(
        run(&["restart", "server", "--id", id], 5)["error"]["code"],
        "SERVICE_CONFIG_CHANGED"
    );
    assert_eq!(
        run(&["status", "--id", id, "--compact"], 0)["deployments"][0]["services"]["server"]["pid"],
        full["services"]["server"]["pid"]
    );
    run(&["stop", "--all"], 0);
}

#[test]
fn external_endpoints_drive_readiness_consumers_and_live_views() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    let repo = TempDir::new().unwrap();
    let state = repo.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    install_loopback_server(repo.path());
    let mut child = Command::new("python3")
        .args(["loopback.py", "0", "private-argv-marker"])
        .current_dir(repo.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let _server = ChildGuard::new(child);
    let port: u16 = BufReader::new(stdout)
        .lines()
        .next()
        .unwrap()
        .unwrap()
        .parse()
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let tcp = listener.local_addr().unwrap().port();
    let yaml = format!(
        r#"
version: 1
project: external
services:
  upstream:
    environments:
      local:
        command: "exit 1"
        reuseExternal: {{ port: {port}, matchCwd: false }}
        route: {{ mode: direct }}
        ready: {{ http: "{{{{ internalUrl }}}}", timeout: 2s }}
  queue:
    environments:
      local:
        command: "exit 1"
        reuseExternal: {{ port: {tcp}, matchCwd: false }}
        ports: [rpc]
        ready: {{ tcp: "127.0.0.1:{{{{ ports.rpc }}}}", timeout: 2s }}
  worker:
    environments:
      local:
        dependsOn: [upstream, queue]
        env: {{ ENDPOINT: "{{{{ services.upstream.internalUrl }}}}", RPC: "{{{{ services.queue.ports.rpc }}}}" }}
        command: 'test "$RUNTREE_PORT_UPSTREAM" = {port} && test "$RPC" = {tcp} && sleep 30'
presets:
  local:
    upstream: local
    queue: local
    worker: local
defaultPreset: local
"#
    );
    let config = repo.path().join("runtree.yaml");
    fs::write(&config, &yaml).unwrap();
    let run = |args: &[&str]| cli_json(repo.path(), &state, args, 0);
    let start = run(&["start", "worker=local", "upstream=local", "queue=local"]);
    let upstream = &start["services"]["upstream"];
    assert_eq!(upstream["action"], "reused");
    assert_eq!(upstream["port"], port);
    assert_eq!(start["services"]["queue"]["ports"]["rpc"], tcp);
    assert_eq!(
        run(&["env", "worker"])["variables"]["ENDPOINT"],
        format!("http://127.0.0.1:{port}")
    );
    assert_eq!(
        run(&["start", "--dry-run"])["services"]["upstream"]["route"]["url"],
        upstream["url"]
    );
    let status = run(&["status"]);
    assert!(!status.to_string().contains("private-argv-marker"));
    assert_eq!(
        status["worktrees"][0]["deployments"][0]["services"]["upstream"]["url"],
        upstream["url"]
    );
    for unsupported in [
        yaml.replace("mode: direct", "mode: proxy"),
        yaml.replace("[rpc]", "[rpc, metrics]"),
    ] {
        fs::write(&config, unsupported).unwrap();
        let err = cli_json(repo.path(), &state, &["start", "--no-wait"], 5);
        assert_eq!(err["error"]["code"], "EXTERNAL_ENDPOINT_CONFLICT");
    }
    run(&["stop", "--force"]);
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());
    fs::write(&config, &yaml).unwrap();
    let explicit = run(&[
        "start",
        "upstream=local",
        "--dry-run",
        "--no-external-reuse",
    ]);
    fs::write(
        personal_file(repo.path(), &state),
        "configMode: merge\nruntime: {allowExternalReuse: false}",
    )
    .unwrap();
    let personal = run(&["start", "upstream=local", "--dry-run"]);
    assert_eq!(personal["services"]["upstream"]["ownership"], "managed");
    assert_eq!(explicit["services"]["upstream"]["ownership"], "managed");
}

#[test]
fn hook_and_service_diagnostics_scrub_commands_without_changing_execution() {
    let repo = TempDir::new().unwrap();
    run_git(repo.path(), &["init", "-b", "main"]);
    run_git(
        repo.path(),
        &[
            "-c",
            "user.name=Dev",
            "-c",
            "user.email=dev@example.com",
            "commit",
            "--allow-empty",
            "-m",
            "fixture",
        ],
    );
    let state = repo.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    for (end, code) in [("true", 0), ("false", 7)] {
        fs::write(
            repo.path().join("runtree.yaml"),
            format!(
                r#"
version: 1
project: redaction
tasks:
  seed:
    secrets: [SEED_TOKEN]
    env: {{ SEED_TOKEN: "private-value" }}
    command: 'echo --token "{{{{ env.SEED_TOKEN }}}}" > marker && {end}'
services:
  worker:
    environments:
      local:
        prepare: [seed]
        secrets: [API_KEY]
        env: {{ API_KEY: "private-value" }}
        command: "API_KEY={{{{ env.API_KEY }}}} sleep 30"
presets:
  local:
    worker: local
defaultPreset: local
"#
            ),
        )
        .unwrap();
        let hook = cli_json(repo.path(), &state, &["wt", "setup", "worker=local"], code);
        assert!(!hook.to_string().contains("private-value"), "{hook}");
        assert!(
            fs::read_to_string(repo.path().join("marker"))
                .unwrap()
                .contains("private-value")
        );
        let dry = cli_json(
            repo.path(),
            &state,
            &["start", "--dry-run", "--no-setup"],
            0,
        );
        assert!(!dry.to_string().contains("private-value"));
    }
}

#[test]
fn deleted_shared_only_owner_releases_its_reference() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("repo");
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: orphan
services:
  cache:
    environments:
      local: { command: "sleep 30", scope: repository }
presets:
  local:
    cache: local
defaultPreset: local
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(
        &repo,
        &[
            "-c",
            "user.name=Dev",
            "-c",
            "user.email=dev@example.com",
            "commit",
            "-m",
            "fixture",
        ],
    );
    run_git(&repo, &["worktree", "add", "-b", "linked", "../linked"]);
    let start = Command::new(runtree_bin())
        .current_dir(&repo)
        .arg("--state-dir")
        .arg(&state)
        .args(["start", "--json"])
        .env("RUNTREE_DAEMON_WATCHDOG_MS", "100")
        .env("RUNTREE_DAEMON_RECONCILE_MS", "100")
        .output()
        .unwrap();
    assert!(start.status.success(), "{start:?}");
    let run = |args: &[&str]| cli_json(&repo, &state, args, 0)["services"]["cache"].clone();
    let linked = cli_json(&repo, &state, &["start", "-w", "linked"], 0);
    let reused = &linked["services"]["cache"];
    assert_eq!(reused["action"], "reused");
    let gc = cli_json(
        &repo,
        &state,
        &["wt", "gc", "--stale", "0s", "--dry-run"],
        0,
    );
    assert_eq!(gc["staleSkipped"][0]["reason"], "active-services");
    assert_eq!(gc["staleSkipped"][0]["activePanes"], 0);
    run_git(&repo, &["switch", "-c", "renamed"]);
    let same = cli_json(&repo, &state, &["start"], 0);
    assert_eq!(
        same["id"],
        serde_json::from_slice::<Value>(&start.stdout).unwrap()["id"]
    );
    assert_eq!(same["services"]["cache"]["pid"], reused["pid"]);
    fs::remove_dir_all(tmp.path().join("linked")).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while fs::read_to_string(state.join("state.json"))
        .unwrap()
        .contains(linked["id"].as_str().unwrap())
    {
        assert!(
            std::time::Instant::now() < deadline,
            "deleted owner retained"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(run(&["start"])["pid"], reused["pid"]);
    assert_eq!(run(&["stop"])["action"], "stopped");
}

#[test]
fn empty_interpolated_commands_and_duplicate_checks_fail_before_launch() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let config = r#"
version: 1
project: validation
services:
  app:
    environments:
      dev:
        command: "{{ env.APP_RUNNER }}"
        envCommand: 'echo "APP_RUNNER=sleep 30"'
        verify: {health: {command: "true"}}
presets: {dev: {app: dev}}
defaultPreset: dev
"#;
    for (yaml, code) in [
        (config.replace("sleep 30", ""), "EMPTY_SERVICE_COMMAND"),
        (
            format!("{config}\nverify: {{app.health: {{command: 'false'}}}}\n"),
            "DUPLICATE_VERIFY_CHECK",
        ),
    ] {
        fs::write(root.join("runtree.yaml"), yaml).unwrap();
        for args in [&["start", "--dry-run"][..], &["start"], &["restart", "app"]] {
            assert_eq!(cli_json(root, &state, args, 2)["error"]["code"], code);
        }
    }
    fs::write(root.join("runtree.yaml"), config).unwrap();
    let result = cli_json(root, &state, &["start"], 0);
    assert_eq!(result["services"]["app"]["action"], "started");
    assert_eq!(
        cli_json(root, &state, &["start"], 0)["services"]["app"]["action"],
        "reused"
    );
}

#[test]
fn targeted_restart_rolls_back_new_claims_and_records_scope_changes() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let config = r#"
version: 1
project: restart
services:
  cache:
    environments:
      dev: {command: sleep 40, scope: repository}
  app:
    environments:
      dev:
        command: sleep 40
        dependsOn: [cache]
        ready: {command: "test -f ok", timeout: 500ms}
presets: {full: {app: dev, cache: dev}}
defaultPreset: full
"#;
    let run = |args: &[&str], code| cli_json(repo, &state, args, code);
    let panes = || run(&["daemon", "status"], 0)["daemon"]["paneCount"].clone();
    fs::write(repo.join("runtree.yaml"), config).unwrap();
    let failed = || {
        let err = run(&["restart", "-p", "full", "cache", "app"], 6);
        assert_eq!(err["error"]["code"], "SERVICE_READY_TIMEOUT");
    };
    failed();
    assert_eq!(panes(), 0);
    let first = run(&["start", "cache=dev"], 0);
    let shared_panes = panes();
    failed();
    assert_eq!(panes(), shared_panes);
    let stopped = run(&["stop", "--id", first["id"].as_str().unwrap()], 0);
    assert_eq!(stopped["services"]["cache"]["action"], "stopped");
    assert_eq!(panes(), 0);

    fs::write(repo.join("ok"), "").unwrap();
    let full = run(&["start"], 0);
    let id = full["id"].as_str().unwrap();
    run(&["stop", "--id", id, "cache"], 0);
    let changed = config.replace("scope: repository", "scope: run");
    fs::write(repo.join("runtree.yaml"), changed).unwrap();
    run(&["restart", "--id", id, "cache"], 0);
    assert!(panes().as_u64().unwrap() > shared_panes.as_u64().unwrap());
    run(&["stop", "--id", id], 0);
    assert_eq!(panes(), 0);
}

#[test]
fn targeted_restart_preserves_shared_endpoints_and_adds_the_invoking_owner() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("repo");
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);
    install_loopback_server(&repo);
    let yaml = r#"
version: 1
project: restart
services:
  server:
    environments:
      local:
        scope: repository
        command: "python3 loopback.py {{ port }}"
        route: { mode: direct }
        ports: [extra]
        ready: { http: "{{ internalUrl }}", timeout: 5s }
presets:
  local:
    server: local
defaultPreset: local
"#;
    fs::write(repo.join("runtree.yaml"), yaml).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "fixture"]);
    run_git(&repo, &["worktree", "add", "-b", "linked", "../linked"]);
    let run = |args: &[&str]| cli_json(&repo, &state, args, 0)["services"]["server"].clone();
    assert_eq!(
        run(&["start", "--dry-run", "--compact"])["ports"],
        serde_json::json!({"extra": null})
    );
    let before = run(&["start"]);
    assert_eq!(run(&["start", "--dry-run"])["ports"], before["ports"]);
    assert_eq!(
        run(&["start", "--dry-run", "--compact", "-w", "linked"])["ports"],
        before["ports"]
    );
    let after = run(&["restart", "server", "-w", "linked"]);
    assert_ne!(before["pid"], after["pid"]);
    assert!(before["port"].is_number() && before["ports"]["extra"].is_number());
    assert_eq!(before["port"], after["port"]);
    assert_eq!(before["ports"], after["ports"]);
    assert_eq!(run(&["stop"])["action"], "kept-shared");
    assert_eq!(run(&["start", "-w", "linked"])["pid"], after["pid"]);
    fs::write(
        repo.join("runtree.yaml"),
        yaml.replace("ports: [extra]", "ports: [changed]"),
    )
    .unwrap();
    let error = cli_json(&repo, &state, &["restart", "server"], 5);
    assert_eq!(error["error"]["code"], "SERVICE_ENDPOINT_CHANGED");
    assert_eq!(run(&["stop", "-w", "linked"])["action"], "stopped");
}

#[test]
fn forced_stop_checks_protocol_before_touching_shared_state() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    let repo = TempDir::new().unwrap();
    let state = repo.path().join("state");
    fs::create_dir(&state).unwrap();
    fs::write(
        repo.path().join("runtree.yaml"),
        r#"
version: 1
project: compatibility
services:
  cache:
    environments:
      local: { command: "sleep 30", scope: repository }
presets:
  local:
    cache: local
defaultPreset: local
"#,
    )
    .unwrap();
    let ledger = state.join("state.json");
    let original = r#"{"sharedOwners":{}}"#;
    fs::write(&ledger, original).unwrap();
    let listener = UnixListener::bind(state.join("daemon.sock")).unwrap();
    let server = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut socket, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&socket).read_line(&mut line).unwrap();
            let req: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(req["method"], "ping");
            let pong = serde_json::json!({"kind":"response","ok":true,"id":req["id"],
                "result":{"type":"pong","data":{"protocolVersion":3,"pid":1,"version":"old",
                  "socketPath":"","startedAt":"","paneCount":0,"routeCount":0,
                  "proxyListening":false,"proxyHttps":false}}});
            writeln!(socket, "{pong}").unwrap();
        }
    });
    for extra in [vec![], vec!["--all"]] {
        let mut args = vec!["stop", "--force"];
        args.extend(extra);
        let out = cli_json(repo.path(), &state, &args, 5);
        assert_eq!(out["error"]["code"], "DAEMON_PROTOCOL_MISMATCH");
        assert_eq!(fs::read_to_string(&ledger).unwrap(), original);
    }
    server.join().unwrap();
}

#[test]
fn legacy_forced_stops_cannot_obtain_an_ownership_snapshot() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    let repo = TempDir::new().unwrap();
    let state = repo.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        repo.path().join("runtree.yaml"),
        r#"
version: 1
project: compatibility
services:
  cache:
    environments:
      local: { command: "sleep 30", scope: repository }
presets:
  local:
    cache: local
defaultPreset: local
"#,
    )
    .unwrap();
    let start = || cli_json(repo.path(), &state, &["start"], 0)["services"]["cache"]["pid"].clone();
    let pid = start();
    let mut socket = UnixStream::connect(state.join("daemon.sock")).unwrap();
    socket
        .set_read_timeout(Some(std::time::Duration::from_secs(3)))
        .unwrap();
    let mut reader = BufReader::new(socket.try_clone().unwrap());
    // Both unversioned and v2 clients require listPanes to succeed before
    // releasing shared references, even when they skip the operation lock.
    for request in [
        serde_json::json!({"id": 1, "method": "listPanes"}),
        serde_json::json!({"id": 2, "method": "listPanes", "protocolVersion": 2}),
    ] {
        writeln!(socket, "{request}").unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let response: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(response["error"]["code"], "DAEMON_PROTOCOL_MISMATCH");
        assert!(response.get("result").is_none());
    }
    assert_eq!(start(), pid);
}

#[test]
fn identical_display_ids_do_not_share_processes_or_stops() {
    let repo = TempDir::new().unwrap();
    let state = repo.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        repo.path().join("runtree.yaml"),
        r#"
version: 1
project: collision
services:
  worker:
    environments:
      api.local:
        command: "sleep 30"
      api-local:
        command: "sleep 30"
presets:
  api.local:
    worker: api.local
  api-local:
    worker: api-local
defaultPreset: api.local
"#,
    )
    .unwrap();
    let run = |args: &[&str]| cli_json(repo.path(), &state, args, 0);
    let a = run(&["start", "-p", "api.local"]);
    let b = run(&["start", "-p", "api-local"]);
    assert_ne!(a["id"], b["id"]);
    assert_ne!(
        a["services"]["worker"]["pid"],
        b["services"]["worker"]["pid"]
    );
    run(&["stop", "-p", "api.local"]);
    assert_eq!(
        run(&["start", "-p", "api-local"])["services"]["worker"]["pid"],
        b["services"]["worker"]["pid"]
    );
}

#[test]
fn persistent_daemon_does_not_supply_an_earlier_callers_environment() {
    let repo = TempDir::new().unwrap();
    let state = repo.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        repo.path().join("runtree.yaml"),
        r#"
version: 1
project: isolation
services:
  bootstrap:
    environments:
      local:
        envCommand: 'echo "OBSERVED=${CALLER_MARKER:-absent}"'
        command: "sleep 30"
  worker:
    environments:
      local:
        envCommand: 'echo "OBSERVED=${CALLER_MARKER:-absent}"'
        command: 'test -z "$CALLER_MARKER" && test "$OBSERVED" = absent && touch ok && sleep 30'
        ready: { command: "test -f ok", timeout: 3s }
presets:
  local:
    bootstrap: local
    worker: local
defaultPreset: local
"#,
    )
    .unwrap();
    for (value, args) in [
        (Some("first"), vec!["start", "bootstrap=local"]),
        (Some("next"), vec!["env", "worker", "--reveal"]),
        (None, vec!["env", "worker", "--reveal", "--refresh-env"]),
        (None, vec!["start", "worker=local"]),
    ] {
        let mut cmd = Command::new(runtree_bin());
        cmd.current_dir(repo.path())
            .arg("--state-dir")
            .arg(&state)
            .arg("--json")
            .args(&args)
            .env_remove("CALLER_MARKER");
        if let Some(v) = value {
            cmd.env("CALLER_MARKER", v);
        }
        let out = cmd.output().unwrap();
        let result: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(out.status.success(), "{result}");
        if args[0] == "env" {
            assert_eq!(result["variables"]["OBSERVED"], value.unwrap_or("absent"));
        }
    }
}

#[test]
fn independent_checkouts_cannot_replace_panes_routes_or_a_live_proxy() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let a = tmp.path().join("one/repo");
    let b = tmp.path().join("two/repo");
    let port = free_port();
    let configure = |repo: &Path, port: u16| {
        fs::create_dir_all(repo).unwrap();
        fs::write(
            repo.join("runtree.yaml"),
            format!(
                r#"
version: 1
project: duplicate
routing: {{ port: {port}, https: false }}
services:
  worker:
    environments:
      local:
        command: "sleep 30"
  http:
    environments:
      local: {{ command: "sleep 30", route: true }}
presets:
  local:
    worker: local
    http: local
defaultPreset: local
"#
            ),
        )
        .unwrap();
    };
    configure(&a, port);
    configure(&b, port);
    let first = cli_json(&a, &state, &["start"], 0);
    let second = cli_json(&b, &state, &["start", "worker=local"], 0);
    assert!(first["id"].is_string());
    assert_ne!(first["id"], second["id"]);
    assert_ne!(
        first["services"]["worker"]["pid"],
        second["services"]["worker"]["pid"]
    );
    cli_json(&b, &state, &["restart", "worker"], 0);
    let healthy = cli_json(&b, &state, &["doctor"], 0);
    assert_eq!(healthy["healthy"], true);
    let concurrent = cli_json(&b, &state, &["start"], 0);
    assert_ne!(first["id"], concurrent["id"]);
    for run in [&first, &concurrent] {
        let url = run["services"]["http"]["url"].as_str().unwrap();
        assert!(url.contains(&format!(
            "{}.duplicate.localhost",
            run["id"].as_str().unwrap()
        )));
    }
    cli_json(
        &b,
        &state,
        &["stop", "--id", concurrent["id"].as_str().unwrap()],
        0,
    );
    let doctor =
        || cli_json(&b, &state, &["doctor"], 1)["checks"]["routingProxy"]["errorCode"].clone();
    let path = b.join("runtree.yaml");
    fs::write(
        &path,
        fs::read_to_string(&path)
            .unwrap()
            .replace("https: false", "https: true"),
    )
    .unwrap();
    assert_eq!(doctor(), "PROXY_CONFIG_CONFLICT");
    configure(&b, free_port());
    assert_eq!(doctor(), "PROXY_CONFIG_CONFLICT");
    let incompatible = cli_json(&b, &state, &["start", "http=local"], 5);
    assert_eq!(incompatible["error"]["code"], "PROXY_CONFIG_CONFLICT");
    cli_json(&b, &state, &["stop", "--all"], 0);
    let again = cli_json(&a, &state, &["start"], 0);
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());
    for (id, old) in first["services"].as_object().unwrap() {
        let live = &again["services"][id];
        assert_eq!(live["action"], "reused");
        assert_eq!(live["pid"], old["pid"]);
    }
}

#[test]
fn targeted_commands_use_the_selected_checkouts_config_and_overrides() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("main");
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);
    run_git(&repo, &["commit", "--allow-empty", "-m", "fixture"]);
    run_git(
        &repo,
        &["worktree", "add", "-b", "feat/app", "../team's app"],
    );
    let app = tmp.path().join("team's app");
    let config = r#"
version: 1
project: selected
tasks:
  seed: {command: touch prepared}
services:
  api:
    environments:
      dev:
        prepare: [seed]
        command: "echo $SOURCE && sleep 60"
        ready: { command: "test -f prepared" }
presets:
  dev:
    api: dev
defaultPreset: dev
"#;
    fs::write(
        app.join("runtree.yaml"),
        config.replace(
            "        prepare:",
            "        env: { SOURCE: linked }\n        prepare:",
        ),
    )
    .unwrap();
    let run = |args: &[&str], code| cli_json(&repo, &state, args, code);
    assert_eq!(run(&["start"], 3)["error"]["code"], "CONFIG_NOT_FOUND");
    let setup = run(&["wt", "setup", "-w", "feat/app", "api=dev"], 0);
    let next = setup["nextActions"][0].as_str().unwrap();
    let command = format!(
        "{} --dry-run --json",
        next.replacen("runtree", "\"$1\" --state-dir \"$2\"", 1)
    );
    let output = Command::new("/bin/sh")
        .current_dir(&repo)
        .args(["-c", &command, "sh"])
        .arg(runtree_bin())
        .arg(&state)
        .output()
        .unwrap();
    assert!(output.status.success(), "{next}: {output:?}");
    let preview: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(preview["selections"]["api"], "dev");
    assert!(app.join("prepared").is_file());
    assert!(!repo.join("prepared").exists());
    let start = run(&["start", "-w", "feat-app", "--compact"], 0);
    assert_eq!(preview["id"], start["id"]);
    let id = start["id"].as_str().unwrap();
    let debug = run(&["prompt", "debug", "--id", id], 0);
    assert!(
        debug["prompt"]
            .as_str()
            .unwrap()
            .contains(&format!("verify --id {id} --check"))
    );
    assert_eq!(start["preset"], "dev");
    assert_eq!(start["services"]["api"]["action"], "started");
    let exec = run(
        &[
            "exec", "-w", "feat/app", "-s", "api", "--", "printenv", "SOURCE",
        ],
        0,
    );
    assert_eq!(exec["stdout"], "linked");
    fs::write(repo.join("runtree.yaml"), config.replace("services:\n", "services:\n  worker:\n    environments:\n      dev:\n        command: echo\n        env: { SOURCE: explicit }\n")
        .replace("    api: dev", "    worker: dev")).unwrap();
    assert_eq!(
        run(&["env", "api", "-w", "feat/app"], 0)["variables"]["SOURCE"],
        "linked"
    );
    let explicit = run(
        &[
            "env",
            "worker",
            "-w",
            "feat/app",
            "--config",
            "runtree.yaml",
        ],
        0,
    );
    assert_eq!(explicit["variables"]["SOURCE"], "explicit");
    fs::write(repo.join("runtree.yaml"), "invalid: [").unwrap();
    assert_eq!(
        run(&["restart", "api", "-w", "feat/app"], 0)["services"]["api"]["action"],
        "restarted"
    );
    let logs = run(&["logs", "api", "-w", "feat/app"], 0);
    assert!(logs.to_string().contains("linked"));
    run(&["stop", "-w", "feat/app"], 0);
}

#[test]
fn repository_workspace_discovers_distinct_linked_configs_from_unconfigured_main() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("main");
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);
    run_git(&repo, &["commit", "--allow-empty", "-m", "fixture"]);
    let run = |args: &[&str], code| cli_json(&repo, &state, args, code);
    assert_eq!(run(&[], 3)["error"]["code"], "CONFIG_NOT_FOUND");
    for (branch, svc, env) in [("alpha", "web", "local"), ("beta", "api", "dev")] {
        run_git(
            &repo,
            &["worktree", "add", "-b", branch, &format!("../{branch}")],
        );
        let path = tmp.path().join(branch);
        fs::write(
            path.join("runtree.yml"),
            format!(
                r#"
version: 1
project: {branch}
services:
  {svc}:
    environments:
      {env}:
        command: "sleep 60"
        links: {{ app: 'https://{branch}.example.test' }}
presets:
  {env}:
    {svc}: {env}
defaultPreset: {env}
"#
            ),
        )
        .unwrap();
    }
    let cold = run(&[], 0);
    let groups = cold["worktrees"].as_array().unwrap();
    assert_eq!(groups.len(), 3);
    assert_eq!(groups[0]["configError"]["code"], "CONFIG_NOT_FOUND");
    assert_eq!(groups[1]["availablePresets"][0], "local");
    assert_eq!(
        groups[2]["deployments"][0]["services"]["api"]["links"][0]["url"],
        "https://beta.example.test"
    );
    let empty = run(&["status", "--compact", "--active"], 0);
    assert_eq!(empty["deployments"], serde_json::json!([]));
    run(&["start", "-w", "beta"], 0);
    let one = run(&["status", "--compact", "--active"], 0);
    assert_eq!(one["deployments"][0]["project"], "beta");
    assert!(one["deployments"][0]["services"]["api"]["pid"].is_number());
    assert_eq!(run(&[], 0)["project"], "beta");
    run(&["start", "-w", "alpha"], 0);
    run_git(&repo, &["worktree", "add", "-b", "broken", "../broken"]);
    fs::write(tmp.path().join("broken/runtree.yaml"), "invalid: [").unwrap();
    let live = run(&["status", "--active"], 0);
    assert_eq!(live["activeDeploymentCount"], 2);
    assert_eq!(live["worktrees"][0]["project"], "alpha");
    assert_eq!(live["worktrees"][1]["project"], "beta");
    assert!(run(&["status", "--compact"], 0)["worktreeIssues"]["broken"].is_string());
    run(&["status", "-w", "broken"], 2);
    let beta = tmp.path().join("beta/runtree.yml");
    let saved = fs::read(&beta).unwrap();
    fs::remove_file(&beta).unwrap();
    let active = run(&["status", "--active"], 0);
    assert_eq!(active["activeDeploymentCount"], 2);
    run(&["stop", "--all"], 0);
    assert_eq!(run(&["daemon", "status"], 0)["daemon"]["paneCount"], 0);
    fs::write(beta, saved).unwrap();
    run(&["stop", "--all"], 0);
    assert_eq!(run(&["daemon", "status"], 0)["daemon"]["paneCount"], 0);
    run_git(&repo, &["worktree", "remove", "--force", "../alpha"]);
    assert_eq!(run(&[], 0)["project"], "beta");
    fs::remove_dir_all(tmp.path().join("beta")).unwrap();
    run(&["status"], 2);
    assert!(!repo.join("runtree.yaml").exists());
}

#[test]
fn hydration_previews_match_scoped_env_files_and_explain_install_decisions() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let repo = tmp.path().join("repo");
    fs::create_dir_all(repo.join("api")).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);
    fs::write(repo.join("api/lock"), "v1").unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: preview
worktree:
  copy: [api/.env]
  clone: [api/deps]
tasks:
  install: {check: test -f installed, command: touch installed}
services:
  api:
    environments:
      local:
        prepare: [install]
        dir: api
        command: sleep 10
        envFiles: [{path: .env, required: true}]
        secrets: [API_SECRET]
        env: { LABEL: "${BUILD_LABEL:?required}" }
      both:
        prepare: [install]
        dir: api
        command: sleep 10
        envFiles: [{path: .env, required: true}]
        env: { LABEL: "${BUILD_LABEL:?required}" }
  ui:
    environments:
      both:
        dir: ui
        command: sleep 10
        envFiles: [{path: .env, required: true}]
presets:
  local:
    api: local
  both:
    api: both
    ui: both
defaultPreset: local
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "fixture"]);
    run_git(&repo, &["worktree", "add", "-b", "linked", "../linked"]);
    let linked = tmp.path().join("linked");
    fs::write(
        repo.join("api/.env"),
        "BUILD_LABEL=from-main\nAPI_SECRET=hidden-preview\n",
    )
    .unwrap();
    fs::create_dir(repo.join("api/deps")).unwrap();
    let run = |args: &[&str], code| cli_json(&linked, &state, args, code);
    let plan = || run(&["wt", "setup", "api=local", "--dry-run"], 0);
    fs::create_dir(linked.join("api/deps")).unwrap();
    let dry = run(&["start", "--dry-run"], 0);
    assert_eq!(dry["validation"]["status"], "deferred");
    assert_eq!(dry["validation"]["pendingEnvFiles"][0], "api/.env");
    assert_eq!(dry["services"]["api"]["env"]["LABEL"], "from-main");
    assert!(!dry.to_string().contains("hidden-preview"));
    assert_eq!(dry["prepare"][0]["check"], "unevaluated");
    let both = run(&["start", "-p", "both", "--dry-run"], 2);
    assert_eq!(both["error"]["code"], "REQUIRED_ENV_FILE_MISSING");
    assert_eq!(
        both["error"]["details"]["validation"]["unverifiedEnvFiles"][0],
        "ui/.env"
    );
    let tolerant = run(
        &["start", "-p", "both", "--dry-run", "--allow-missing-env"],
        0,
    );
    assert_eq!(tolerant["validation"]["status"], "unverified");
    let skipped = run(&["start", "--dry-run", "--no-setup", "--no-tasks"], 2);
    assert_eq!(
        skipped["error"]["details"]["validation"]["status"],
        "missing"
    );
    assert!(!linked.join("api/.env").exists() && !linked.join("installed").exists());
    run(&["wt", "setup", "api=local"], 0);
    assert!(linked.join("installed").exists());
    let clean_dry = run(&["start", "--dry-run"], 0);
    assert_eq!(clean_dry["validation"]["status"], "complete");
    assert!(clean_dry["validation"].get("pendingEnvFiles").is_none());
    assert!(
        clean_dry["validation"]["validated"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "envFiles")
    );
    let fresh = plan();
    assert_eq!(fresh["prepare"][0]["check"], "unevaluated");
}

#[test]
fn reuse_checks_readiness_without_adopting_external_processes() {
    let repo = TempDir::new().unwrap();
    let state = repo.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    fs::write(
        repo.path().join("runtree.yaml"),
        format!(
            r#"
version: 1
project: reuse
services:
  external:
    environments:
      local:
        scope: repository
        command: "exit 1"
        reuseExternal: {{ port: {port}, matchCwd: false }}
        ready: {{ command: "test -f allowed", timeout: 250ms }}
  managed:
    environments:
      local:
        command: "echo upstream=http://localhost:9123 && sleep 30"
        route: {{ mode: direct }}
        ready: {{ command: "test -f allowed", timeout: 250ms }}
presets:
  local:
    external: local
    managed: local
defaultPreset: local
"#
        ),
    )
    .unwrap();
    let run = |args: &[&str], code| cli_json(repo.path(), &state, args, code);
    let timeout = run(&["start", "external=local"], 6);
    assert_eq!(timeout["error"]["code"], "SERVICE_READY_TIMEOUT");
    assert!(timeout["error"]["details"].get("recentLogs").is_none());
    let external = run(&["start", "external=local", "--no-wait"], 0);
    assert_eq!(external["services"]["external"]["action"], "reused");
    assert!(external["services"]["external"].get("recentLogs").is_none());
    let first = run(&["start", "managed=local", "--no-wait"], 0);
    let failed = run(&["start", "managed=local"], 6);
    assert_eq!(failed["error"]["code"], "SERVICE_READY_TIMEOUT");
    assert_eq!(failed["error"]["details"]["portsMentionedInLogs"][0], 9123);
    assert_eq!(failed["error"]["details"]["runnerAvailable"], true);
    assert_eq!(failed["error"]["details"]["phase"], "readiness");
    assert!(failed["error"]["details"]["listeningPorts"].is_null());
    fs::write(repo.path().join("allowed"), "").unwrap();
    let again = run(&["start", "managed=local"], 0);
    assert_eq!(
        again["services"]["managed"]["pid"],
        first["services"]["managed"]["pid"]
    );
    assert_eq!(
        run(&["stop", "external"], 0)["services"]["external"]["action"],
        "kept-external"
    );
}

#[test]
fn deployment_lifecycle_is_independent_of_unhydrated_siblings() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("repo");
    fs::create_dir_all(repo.join("api")).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);
    fs::write(repo.join("api/.gitignore"), ".env.base\n").unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: isolation
routing: { enabled: false }
services:
  helper:
    environments:
      local:
        scope: repository
        command: "sleep 60"
      other:
        scope: repository
        command: "sleep 60"
  api:
    environments:
      local:
        dir: api
        envCommand: "cat ../local.vars"
        dependsOn: [helper]
        envFiles: [{path: .env.base, required: true}]
        env: { LABEL: "${ISOLATION_REQUIRED:?supply a label}" }
        command: "echo isolated-runner && sleep 60"
      other:
        dir: api
        envCommand: "cat ../local.vars"
        dependsOn: [helper]
        envFiles: [{path: .env.base, required: true}]
        env: { LABEL: "${ISOLATION_REQUIRED:?supply a label}" }
        command: "echo isolated-runner && sleep 60"
presets:
  local:
    helper: local
    api: local
  other:
    helper: other
    api: other
defaultPreset: local
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "fixture"]);
    run_git(&repo, &["worktree", "add", "-b", "cold", "../cold"]);
    let file = repo.join("api/.env.base");
    fs::write(repo.join("local.vars"), "SOURCE_LABEL=main\n").unwrap();
    fs::write(tmp.path().join("cold/local.vars"), "SOURCE_LABEL=cold\n").unwrap();
    fs::write(&file, "ISOLATION_REQUIRED=one\n").unwrap();
    let run = |args: &[&str], exit| cli_json(&repo, &state, args, exit);
    let preview = run(&["start", "-p", "other", "--dry-run"], 0);
    assert_eq!(
        preview["startupOrder"],
        serde_json::json!(["helper", "api"])
    );
    assert_eq!(
        run(&["start", "unknown=local", "--dry-run"], 3)["error"]["code"],
        "SERVICE_NOT_FOUND"
    );
    let started = run(&["start", "-p", "other"], 0);
    let pid = started["services"]["api"]["pid"].as_u64().unwrap();
    let reuse = run(&["start", "-p", "other", "--dry-run"], 0);
    assert_eq!(reuse["services"]["api"]["wouldReuse"]["pid"], pid);
    let again = run(&["start", "-p", "other"], 0);
    assert!(
        again["services"]
            .as_object()
            .unwrap()
            .values()
            .all(|s| s["action"] == "reused")
    );
    let cold = run(&["status", "-w", "cold", "--compact"], 0);
    assert_eq!(
        cold["deployments"][0]["missingRequiredEnvFiles"][0],
        ".env.base"
    );
    assert_eq!(
        cold["deployments"][0]["missingRequiredEnvVars"][0],
        "ISOLATION_REQUIRED"
    );
    assert_eq!(run(&["status", "--active"], 0)["activeDeploymentCount"], 1);
    let sibling_file = tmp.path().join("cold/api/.env.base");
    assert!(!sibling_file.exists());
    fs::write(&sibling_file, "ISOLATION_REQUIRED=two\n").unwrap();
    let sibling_env = run(&["env", "api", "-w", "cold", "-p", "other", "--reveal"], 0);
    assert_eq!(sibling_env["variables"]["SOURCE_LABEL"], "cold");
    let shared = run(&["start", "helper=other", "-w", "cold"], 0);
    assert_eq!(shared["services"]["helper"]["action"], "reused");
    fs::remove_file(sibling_file).unwrap();
    assert_eq!(run(&["status", "--active"], 0)["activeDeploymentCount"], 2);
    fs::remove_file(&file).unwrap();
    for args in [
        &["start", "-p", "other", "--dry-run"][..],
        &["start", "-p", "other"],
        &["restart", "-p", "other"],
    ] {
        let error = &run(args, 2)["error"];
        assert_eq!(error["code"], "REQUIRED_ENV_FILE_MISSING");
        let details = &error["details"];
        assert_eq!(details["service"], "api");
        assert_eq!(details["env"], "api=other,helper=other");
        assert_eq!(details["worktree"], started["worktree"]);
        assert_eq!(details["phase"], "resolve");
        assert_eq!(details["scope"], "services.api.environments.other.envFiles");
        let root = repo.canonicalize().unwrap();
        assert_eq!(
            details["resolvedPath"],
            root.join("api/.env.base").to_str().unwrap()
        );
        assert_eq!(
            details["searchedPaths"][1],
            root.join(".env.base").to_str().unwrap()
        );
    }
    let live = run(&["status", "-w", "current", "-p", "other", "--compact"], 0);
    assert_eq!(
        live["deployments"][0]["services"]["api"]["pid"], pid,
        "failed restart must preserve the runner"
    );
    let logs = run(&["logs", "api", "-p", "other"], 0);
    assert!(logs.to_string().contains("isolated-runner"));
    assert_eq!(
        run(&["stop", "api", "-p", "other"], 0)["services"]["api"]["action"],
        "stopped"
    );
    run(&["stop", "--all"], 0);
    assert_eq!(run(&["daemon", "status"], 0)["daemon"]["paneCount"], 0);
}

#[test]
fn resolution_errors_preserve_scope_without_echoing_secret_commands() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    run_git(repo, &["init", "-b", "main"]);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: context
services:
  app:
    environments:
      local:
        envFiles: [{path: .env.base, required: true}]
        command: "sleep 30"
        env:
          KEY: "${MISSING_CONTEXT_VAR:?supply this variable}"
      remote:
        envFiles: [{path: .env.base, required: true}]
        envCommand: {"command": "echo sensitive-stdout-123; exit 9", "hint": "Refresh your session"}
        command: "sleep 30"
presets:
  local:
    app: local
  remote:
    app: remote
defaultPreset: local
"#,
    )
    .unwrap();
    let dry = |env| cli_json(repo, &state, &["start", "--dry-run", "-p", env], 2);
    let root = dry("local");
    assert_eq!(
        root["error"]["details"]["scope"],
        "services.app.environments.local.envFiles"
    );
    fs::write(repo.join(".env.base"), "EXAMPLE=ok").unwrap();
    let local = dry("local");
    assert_eq!(
        local["error"]["details"]["scope"],
        "services.app.environments.local"
    );
    assert!(
        local["error"]["message"]
            .as_str()
            .unwrap()
            .contains("supply this variable")
    );
    let remote = dry("remote");
    assert_eq!(remote["error"]["code"], "ENV_COMMAND_FAILED");
    assert_eq!(remote["error"]["hint"], "Refresh your session");
    assert_eq!(remote["error"]["details"]["phase"], "envCommand");
    assert_eq!(remote["error"]["details"]["service"], "app");
    assert_eq!(remote["error"]["details"]["processExitCode"], 9);
    assert!(!remote.to_string().contains("sensitive-stdout-123"));
}

#[test]
fn live_route_overrides_match_runner_env_exec_and_shell() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path();
    run_git(repo, &["init", "-b", "main"]);
    fs::write(
        repo.join(".env"),
        "PORT=3100\nHOST=keep-me\nAPI_SECRET=hidden-value\n",
    )
    .unwrap();
    let fixed = free_port();
    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: routeenv
routing: {{ mode: direct, host: example.test }}
services:
  app:
    environments:
      local:
        envFiles: [.env]
        secrets: [API_SECRET]
        command: 'echo "$PORT:$HOST" > observed && sleep 60'
        route: true
        ready: {{ command: "test -s observed", timeout: 5s }}
  custom:
    environments:
      local:
        envFiles: [.env]
        command: 'echo "$WEB_PORT:$WEB_HOST" > custom && sleep 60'
        route: {{ portVar: WEB_PORT, hostVar: WEB_HOST, appPort: {fixed} }}
        ready: {{ command: "test -s custom", timeout: 5s }}
presets:
  local:
    app: local
    custom: local
defaultPreset: local
"#
        ),
    )
    .unwrap();
    let run = |args: &[&str]| cli_json(repo, &state, args, 0);
    assert_eq!(run(&["env", "app"])["variables"]["PORT"], "3100");
    let dry = run(&["start", "--dry-run"]);
    assert_eq!(
        dry["services"]["app"]["route"]["url"],
        "http://example.test:<app-port>"
    );
    assert_eq!(
        dry["services"]["custom"]["route"]["url"],
        format!("http://example.test:{fixed}")
    );
    assert_eq!(
        cli_json(repo, &state, &["url", "app"], 3)["error"]["code"],
        "SERVICE_NOT_RUNNING"
    );
    let started = run(&["start"]);
    let port = started["services"]["app"]["port"]
        .as_u64()
        .unwrap()
        .to_string();
    assert_eq!(
        run(&["start", "--dry-run"])["services"]["app"]["route"]["url"],
        format!("http://example.test:{port}")
    );
    assert_eq!(
        fs::read_to_string(repo.join("observed")).unwrap().trim(),
        format!("{port}:keep-me")
    );
    let app = run(&["env", "app"]);
    assert_eq!(app["variables"]["PORT"], port);
    assert_eq!(app["variables"]["HOST"], "keep-me");
    assert!(!app.to_string().contains("hidden-value"));
    let configured = run(&["env", "app", "--configured"]);
    assert_eq!(configured["variables"]["PORT"], "3100");
    assert_eq!(configured["variables"]["RUNTREE_PORT_APP"], port);
    let custom = run(&["env", "custom"]);
    assert_eq!(custom["variables"]["WEB_PORT"], fixed.to_string());
    assert_eq!(custom["variables"]["WEB_HOST"], "example.test");
    assert_eq!(custom["variables"]["PORT"], "3100");
    assert_eq!(
        fs::read_to_string(repo.join("custom")).unwrap().trim(),
        format!("{fixed}:example.test")
    );
    assert_eq!(
        run(&["exec", "-s", "app", "--", "printenv", "PORT"])["stdout"],
        port
    );
    assert_eq!(
        run(&[
            "exec",
            "-s",
            "app",
            "--configured",
            "--",
            "printenv",
            "PORT"
        ])["stdout"],
        "3100"
    );
    assert_eq!(
        run(&[
            "exec",
            "-s",
            "app",
            "--set",
            "PORT=9200",
            "--",
            "printenv",
            "PORT"
        ])["stdout"],
        "9200"
    );
    let shell = repo.join("show-port");
    fs::write(&shell, "#!/bin/sh\nprintf '%s' \"$PORT\"\n").unwrap();
    fs::set_permissions(&shell, fs::Permissions::from_mode(0o700)).unwrap();
    for (flags, expected) in [(&[][..], port.as_str()), (&["--configured"][..], "3100")] {
        let out = Command::new(runtree_bin())
            .env("SHELL", &shell)
            .arg("--state-dir")
            .arg(&state)
            .args(["shell", "app"])
            .args(flags)
            .current_dir(repo)
            .output()
            .unwrap();
        assert_eq!(out.stdout, expected.as_bytes());
    }
}

#[test]
fn status_keeps_exited_runners_and_targets_only_the_requested_run() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(repo.join("runtree.yaml"), r#"
version: 1
project: late
services:
  app:
    environments:
      one:
        command: "echo first; touch up; until test -f quit; do sleep 0.02; done; echo final; exit 31"
        ready: {command: test -f up}
      two:
        command: "echo unrelated; sleep 40"
        ready: {command: "false", timeout: 1s}
  config:
    environments:
      local: {exports: {value: example}}
"#).unwrap();
    let run = |args: &[&str]| cli_json(repo, &state, args, 0);
    let a = run(&["start", "app=one", "config=local"]);
    assert_eq!(a["services"]["app"]["readiness"], "passed");
    assert!(a["services"]["config"].get("recentLogs").is_none());
    let b = run(&["start", "app=two", "--no-wait", "--compact"]);
    assert_eq!(b["services"]["app"]["readiness"], "skipped");
    let id = a["id"].as_str().unwrap();
    fs::write(repo.join("quit"), "").unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let status = run(&["status", "--id", id, "--compact"]);
        let svc = &status["deployments"][0]["services"]["app"];
        assert!(svc.get("recentLogs").is_none());
        if svc["state"] == "stopped" {
            assert_eq!(svc["processExitCode"], 31);
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{status}");
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    let status = run(&["status", "--id", id, "--logs", "1", "--compact"]);
    assert!(!status.to_string().contains("unrelated"));
    let svc = &status["deployments"][0]["services"]["app"];
    assert_eq!(svc["recentLogs"], serde_json::json!(["final"]));
    assert_eq!(svc["logsTruncated"], true);
    let full = run(&["status", "--id", id, "--logs", "25"]);
    let app = &full["worktrees"][0]["deployments"][0]["services"]["app"];
    assert_eq!(app["recentLogs"], serde_json::json!(["first", "final"]));
}

#[test]
fn verification_reports_runner_exit_without_discarding_the_failed_check() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: observing
services:
  app:
    environments:
      local:
        command: "touch up; until test -f quit; do sleep 0.02; done; echo stopped; exit 33"
        ready: {command: test -f up}
        verify:
          inspect: {command: "touch quit; sleep 0.5; exit 9"}
  other:
    environments:
      local: {command: "echo unrelated; sleep 40"}
"#,
    )
    .unwrap();
    let result = cli_json(repo, &state, &["start", "app=local", "other=local"], 6);
    let err = &result["error"];
    assert_eq!(err["code"], "VERIFY_FAILED");
    assert!(
        err["hint"]
            .as_str()
            .unwrap()
            .contains("--check app.inspect")
    );
    let details = &err["details"];
    assert_eq!(details["checks"][0]["failure"]["processExitCode"], 9);
    assert_eq!(details["runRecorded"], true);
    let rows = details["services"].as_array().unwrap();
    let app = rows.iter().find(|row| row["serviceId"] == "app").unwrap();
    assert_eq!(app["state"], "stopped");
    assert_eq!(app["processExitCode"], 33);
    assert_eq!(details["serviceLogs"]["app"]["recentLogs"][0], "stopped");
    assert!(details["serviceLogs"].get("other").is_none());
}

#[test]
fn observed_runner_exit_without_readiness_rolls_back_before_recording() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: observed
services:
  worker:
    environments:
      local:
        command: "echo worker-stopped; touch exited; exit 42"
        afterReady: [finish]
tasks:
  finish:
    command: "until test -f exited; do sleep 0.01; done; sleep 0.5"
    timeout: 5s
"#,
    )
    .unwrap();
    let failure = cli_json(repo, &state, &["start", "worker=local", "--compact"], 7);
    assert_eq!(failure["error"]["code"], "SERVICE_EXITED");
    let details = &failure["error"]["details"];
    assert_eq!(details["phase"], "startup");
    assert_eq!(details["environment"], "local");
    assert_eq!(details["processExitCode"], 42);
    assert_eq!(details["runnerAvailable"], false);
    assert!(details["recentLogs"].to_string().contains("worker-stopped"));
    assert!(
        !failure["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("runtree logs")
    );
    let status = cli_json(repo, &state, &["status", "--compact"], 0);
    assert_eq!(status["deployments"], serde_json::json!([]));
}

#[test]
fn compact_lifecycle_summarizes_success_and_retains_failure_diagnostics() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("repo");
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: compact
routing: { mode: direct }
services:
  app:
    environments:
      local:
        prepare: [seed]
        verify: {"check": {"command": "test ! -f broken"}}
        secrets: [APP_TOKEN]
        env: { APP_TOKEN: "hidden-test-value" }
        command: |
          for i in 1 2 3 4 5 6 7 8 9 10 11; do echo line-$i; done
          printf '\033[31mERROR\033[0m TOKEN=%s\n' "$APP_TOKEN" >&2
          sleep 60
        route: true
        beforeStart: [sync]
      other:
        prepare: [seed]
        command: "sleep 60"
        route: true
        beforeStart: [sync]
tasks:
  seed: {command: touch prepared, check: test -f prepared}
  sync:
    command: |
      if test -f fail; then echo broken-task >&2; exit 23; fi
      test -f prepared || exit 1
      printf 'verbose-task-output%12000d' 1
presets:
  local:
    app: local
  other:
    app: other
defaultPreset: local
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "fixture"]);
    run_git(&repo, &["worktree", "add", "-b", "linked", "../linked"]);
    let linked = tmp.path().join("linked");
    let run = |args: &[&str], exit| cli_json(&linked, &state, args, exit);
    let start = run(&["start", "--compact"], 0);
    assert_eq!(start["ok"], true);
    assert_eq!(start["worktree"], "linked");
    assert_eq!(start["preset"], "local");
    assert_eq!(start["tasks"]["seed"]["status"], "completed");
    assert_eq!(start["services"]["app"]["action"], "started");
    assert_eq!(start["services"]["app"]["state"], "running");
    assert_eq!(start["services"]["app"]["readiness"], "not-configured");
    let app = &start["services"]["app"];
    assert_eq!(app["logsTruncated"], true);
    assert_eq!(app["recentLogs"].as_array().unwrap().len(), 10);
    assert_eq!(app["recentLogs"][0], "line-3");
    assert_eq!(app["recentLogs"][9], "ERROR TOKEN=***REDACTED***");
    assert_eq!(start["verify"]["status"], "passed");
    assert_eq!(start["verify"]["passed"], 1);
    assert_eq!(start["tasks"]["sync"]["exitCode"], 0);
    assert!(start["tasks"]["sync"]["durationMs"].is_number());
    assert!(!start.to_string().contains("verbose-task-output"));
    let again = run(&["start", "--compact", "--no-verify"], 0);
    assert_eq!(again["services"]["app"]["action"], "reused");
    assert!(again["services"]["app"].get("recentLogs").is_none());
    assert_eq!(again["verify"]["status"], "skipped");
    assert_eq!(again["tasks"]["seed"]["status"], "skipped");
    let status = run(&["status", "-w", "current", "--compact"], 0);
    for key in ["ownership", "port", "url", "pid"] {
        let value = &start["services"]["app"][key];
        assert!(!value.is_null(), "{key}: {start}");
        assert_eq!(value, &status["deployments"][0]["services"]["app"][key]);
        assert_eq!(value, &again["services"]["app"][key]);
    }
    let hot = run(&["restart", "app", "--compact"], 0);
    assert_eq!(hot["services"]["app"]["action"], "restarted");
    assert!(hot["services"]["app"]["recentLogs"].is_array());
    assert_eq!(hot["verify"]["status"], "skipped");
    let full = run(&["restart"], 0);
    assert_eq!(full["services"]["app"]["recentLogs"], app["recentLogs"]);
    let sync = full["tasksRan"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["taskId"] == "sync")
        .unwrap();
    assert!(sync["output"].as_str().unwrap().len() > 10_000);
    assert_eq!(full["verifyResults"][0]["id"], "app.check");
    assert_eq!(full["verify"]["status"], "passed");
    let compact = run(&["restart", "--compact"], 0);
    assert_eq!(compact["verify"]["status"], "passed");
    assert_eq!(compact["tasks"]["sync"]["exitCode"], 0);
    assert!(!compact.to_string().contains("verbose-task-output"));
    fs::write(linked.join("broken"), "").unwrap();
    let verify = run(&["start", "--compact"], 6);
    assert_eq!(verify["error"]["details"]["checks"][0]["id"], "app.check");
    let retry = run(&["verify", "--check", "app.check"], 6);
    for result in [&verify, &retry] {
        assert_eq!(
            result["error"]["details"]["serviceLogs"]["app"]["recentLogs"][0],
            "line-1"
        );
    }
    fs::write(linked.join("fail"), "").unwrap();
    let failed = run(&["restart", "--compact"], 7);
    assert_eq!(failed["error"]["code"], "TASK_FAILED");
    assert_eq!(failed["error"]["details"]["processExitCode"], 23);
    assert_eq!(failed["error"]["details"]["output"], "broken-task");
    assert_eq!(failed["error"]["details"]["trigger"], "beforeStart");
    let other = run(&["start", "-p", "other", "--compact", "--no-tasks"], 0);
    assert_eq!(other["verify"]["status"], "not-configured");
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
    let help_out = Command::new(runtree_bin()).arg("--help").output().unwrap();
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
    let docs_out = Command::new(runtree_bin()).arg("docs").output().unwrap();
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

    let schema_flag_out = Command::new(runtree_bin())
        .args(["docs", "--schema"])
        .output()
        .unwrap();
    assert!(schema_flag_out.status.success());
    let schema_json: Value = serde_json::from_slice(&schema_flag_out.stdout).unwrap();
    assert!(schema_json.to_string().contains("routing"));

    let schema_alias_out = Command::new(runtree_bin()).arg("schema").output().unwrap();
    assert!(schema_alias_out.status.success());
    assert_eq!(schema_flag_out.stdout, schema_alias_out.stdout);

    // 1b. Aliases (`ps`, `up`, `worktree`) and `daemon tls status`
    let ps_out = Command::new(runtree_bin())
        .args(["ps", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(ps_out.status.success());
    let wt_alias_out = Command::new(runtree_bin())
        .args(["worktree", "list", "--json"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(wt_alias_out.status.success());
    let tls_out = Command::new(runtree_bin())
        .args(["daemon", "tls", "status", "--json"])
        .output()
        .unwrap();
    assert!(tls_out.status.success());

    // 2. completion
    let comp_out = Command::new(runtree_bin())
        .args(["completion", "zsh"])
        .output()
        .unwrap();
    assert!(comp_out.status.success());

    // 3. doctor --json
    let doc_out = Command::new(runtree_bin())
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
    let dry_out = Command::new(runtree_bin())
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
    let doc_conflict = Command::new(runtree_bin())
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
    let stg_out = Command::new(runtree_bin())
        .args(["start", "--preset", "staging", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert_eq!(stg_out.status.code(), Some(4));

    // 6. run one-shot task
    let task_out = Command::new(runtree_bin())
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

    let init_dry = Command::new(runtree_bin())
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
    let init_default = Command::new(runtree_bin())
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
    let init_real = Command::new(runtree_bin())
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
    let agents_only = Command::new(runtree_bin())
        .args(["init", "--agents-only", "--yes", "--json"])
        .current_dir(&fresh)
        .output()
        .unwrap();
    assert!(agents_only.status.success());
}

#[test]
fn end_to_end_parallel_worktrees_reverse_proxy_shared_refcount_and_fail_fast() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    let proxy_port = free_port();
    let shared_port = free_port();
    let wrong_port = free_port();

    // Tiny Python 3 HTTP server returning worktree slug + env var so we can test built-in reverse proxy routing!
    fs::write(
        repo.join("srv.py"),
        r#"
import http.server, os, socketserver, sys
port = int(sys.argv[1] if len(sys.argv) > 1 else os.environ.get("PORT", "8000"))
slug = os.environ.get("RUNTREE_WORKTREE_SLUG", "unknown")
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = f"slug={slug}".encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args): pass
socketserver.TCPServer.allow_reuse_address = True
with socketserver.TCPServer(("127.0.0.1", port), H) as httpd:
    print(f"READY_ON_{port}", flush=True)
    httpd.serve_forever()
"#,
    )
    .unwrap();

    fs::write(
        repo.join("crash.sh"),
        "#!/bin/sh\necho 'CRASH_BOOT_SECRET=supersecret999'\nexit 42\n",
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: e2eapp
routing:
  enabled: true
  https: false
  tld: localhost
  port: {proxy_port}
services:
  db:
    environments:
      local:
        command: "python3 srv.py {shared_port}"
        scope: repository
        ready:
          tcp: "127.0.0.1:{shared_port}"
          timeout: 15s
        reuseExternal:
          port: {shared_port}
          matchCwd: false
  web:
    environments:
      local:
        command: "python3 srv.py"
        dependsOn: [db]
        beforeStart: [prep]
        route: true
        ready:
          http: "{{{{ url }}}}/"
          timeout: 15s
  crasher:
    environments:
      broken:
        secrets: [CRASH_BOOT_SECRET]
        env:
          CRASH_BOOT_SECRET: "supersecret999"
        command: "sh crash.sh"
        ready:
          tcp: "127.0.0.1:65432"
          timeout: 30s
  cmdready:
    environments:
      cmdprobe:
        command: "sh -c 'sleep 0.3 && touch .cmd_ready_ok && sleep 30'"
        ready:
          command: "test -f .cmd_ready_ok"
          timeout: 10s
          interval: 150ms
  wrongport:
    environments:
      badport:
        command: "python3 srv.py {wrong_port}"
        route:
          subdomain: wp
        ready:
          http: "{{{{ url }}}}/"
          timeout: 2s
          interval: 200ms
tasks:
  prep:
    command: "echo PREP_DONE > .prep_ran"
presets:
  local:
    db: local
    web: local
  broken:
    crasher: broken
  cmdprobe:
    cmdready: cmdprobe
  badport:
    wrongport: badport
defaultPreset: local
"#
        ),
    )
    .unwrap();

    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "initial"]);

    // Create second worktree `feat-a`
    let wt_feat = tmp.path().join("feat-a");
    run_git(
        &repo,
        &["worktree", "add", "-b", "feat-a", wt_feat.to_str().unwrap()],
    );

    let sock = tmp.path().join("daemon.sock");
    let _daemon_guard = DaemonGuard::for_socket(&sock);

    // 1. Start the same selection as the local preset, in reverse order.
    let s1 = Command::new(runtree_bin())
        .args(["start", "web=local", "db=local", "-w", "main", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(
        s1.status.success(),
        "start main failed: stdout={} stderr={}",
        String::from_utf8_lossy(&s1.stdout),
        String::from_utf8_lossy(&s1.stderr)
    );
    assert!(
        repo.join(".prep_ran").exists(),
        "beforeStart task should have executed"
    );

    // 1b. Restart only `web` using uniform positional service syntax (`runtree restart web -w main`)
    let rs_web = Command::new(runtree_bin())
        .args(["restart", "web", "-w", "main", "-p", "local", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(
        rs_web.status.success(),
        "restart web failed: {}",
        String::from_utf8_lossy(&rs_web.stdout)
    );
    let rs_json: Value = serde_json::from_slice(&rs_web.stdout).unwrap();
    assert_eq!(rs_json["services"].as_object().unwrap().len(), 1);
    assert!(rs_json["services"]["web"].is_object());

    // 2. Start `feat-a` in `local` simultaneously (reuses shared `db`!)
    let s2 = Command::new(runtree_bin())
        .args(["start", "-w", "feat-a", "-p", "local", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(
        s2.status.success(),
        "start feat-a failed: stdout={} stderr={}",
        String::from_utf8_lossy(&s2.stdout),
        String::from_utf8_lossy(&s2.stderr)
    );
    let s2_json: Value = serde_json::from_slice(&s2.stdout).unwrap();
    let db_action = &s2_json["services"]["db"];
    assert_eq!(db_action["action"], "reused");

    // 3. Verify `status --routes --json` and `daemon routes --json` list BOTH worktree hostnames!
    let status_routes_out = Command::new(runtree_bin())
        .args(["status", "--routes", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(status_routes_out.status.success());
    let status_routes_txt = String::from_utf8_lossy(&status_routes_out.stdout);
    assert!(status_routes_txt.contains("e2eapp.localhost"));
    assert!(status_routes_txt.contains("feat-a.e2eapp.localhost"));

    let routes_out = Command::new(runtree_bin())
        .args(["daemon", "routes", "--json"])
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(routes_out.status.success());
    let routes_txt = String::from_utf8_lossy(&routes_out.stdout);
    assert!(routes_txt.contains("e2eapp.localhost"));
    assert!(routes_txt.contains("feat-a.e2eapp.localhost"));

    // Send actual HTTP requests over TCP to the built-in proxy verifying Host-header routing to each worktree!
    use std::io::{Read as _, Write as _};
    use std::net::TcpStream;
    for (host, expected_body) in [
        (
            format!("{}.e2eapp.localhost", rs_json["id"].as_str().unwrap()),
            "slug=main",
        ),
        (
            format!(
                "{}.feat-a.e2eapp.localhost",
                s2_json["id"].as_str().unwrap()
            ),
            "slug=feat-a",
        ),
    ] {
        let mut s = TcpStream::connect(format!("127.0.0.1:{proxy_port}")).unwrap();
        let req =
            format!("GET / HTTP/1.1\r\nHost: {host}:{proxy_port}\r\nConnection: close\r\n\r\n");
        s.write_all(req.as_bytes()).unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        assert!(resp.contains(expected_body), "host={host} resp={resp}");
    }

    // Verify logs command works cleanly with global `-w`
    let logs_out = Command::new(runtree_bin())
        .args(["logs", "web", "-w", "main", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(logs_out.status.success());
    assert!(String::from_utf8_lossy(&logs_out.stdout).contains("READY_ON_"));

    // 4. Test fail-fast SERVICE_EXITED (exit code 7, < 5s instead of 30s timeout, secrets scrubbed!)
    let crash_start = std::time::Instant::now();
    let crash_out = Command::new(runtree_bin())
        .args(["start", "-w", "main", "-p", "broken", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert_eq!(
        crash_out.status.code(),
        Some(7),
        "expected exit 7, got {:?}: {}",
        crash_out.status.code(),
        String::from_utf8_lossy(&crash_out.stdout)
    );
    assert!(
        crash_start.elapsed().as_secs() < 6,
        "fail-fast took too long: {:?}",
        crash_start.elapsed()
    );
    let crash_txt = String::from_utf8_lossy(&crash_out.stdout);
    assert!(crash_txt.contains("SERVICE_EXITED"));
    assert!(crash_txt.contains("***REDACTED***"));
    assert!(!crash_txt.contains("supersecret999"));

    // 4b. Test `ready: { command: "test -f .cmd_ready_ok" }` exec probe
    let cmd_ready_out = Command::new(runtree_bin())
        .args(["start", "-w", "main", "-p", "cmdprobe", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(
        cmd_ready_out.status.success(),
        "cmdprobe failed: {}",
        String::from_utf8_lossy(&cmd_ready_out.stdout)
    );
    let _ = Command::new(runtree_bin())
        .args(["stop", "-w", "main", "-p", "cmdprobe", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output();

    // 4c. Test wrong-port timeout diagnostic (`exit 6` + `details.listeningPorts` + hint naming wrong_port!)
    let wp_out = Command::new(runtree_bin())
        .args(["start", "-w", "main", "-p", "badport", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert_eq!(wp_out.status.code(), Some(6));
    let wp_json: Value = serde_json::from_slice(&wp_out.stdout).unwrap();
    assert_eq!(wp_json["error"]["code"], "SERVICE_READY_TIMEOUT");
    assert!(
        wp_json["error"]["hint"]
            .as_str()
            .unwrap()
            .contains(&format!("localhost:{wrong_port}")),
        "expected wrong-port hint naming {wrong_port}, got: {}",
        wp_json
    );
    assert!(
        wp_json["error"]["details"]["listeningPorts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_u64() == Some(wrong_port as u64))
    );
    let _ = Command::new(runtree_bin())
        .args(["stop", "-w", "main", "-p", "badport", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output();

    // 5. Stop feat-a -> shared `db` must be kept-shared while main still uses it!
    let stop_feat = Command::new(runtree_bin())
        .args(["stop", "-w", "feat-a", "-p", "local", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(stop_feat.status.success());
    let stop_feat_json: Value = serde_json::from_slice(&stop_feat.stdout).unwrap();
    let db_stop_action = &stop_feat_json["services"]["db"];
    assert_eq!(db_stop_action["action"], "kept-shared");

    // 6. Stop main -> shared `db` now cleanly stops!
    let stop_main = Command::new(runtree_bin())
        .args(["stop", "-w", "main", "-p", "local", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(stop_main.status.success());

    // 7. Shut down isolated test daemon cleanly
    let daemon_stop = Command::new(runtree_bin())
        .args(["daemon", "stop", "--json"])
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(daemon_stop.status.success());
}

#[test]
fn end_to_end_zero_change_path_routing_and_loopback_internal_urls() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    let proxy_port = free_port();

    // Minimal server echoing its own role, requested path, and resolved loopback template vars
    fs::write(
        repo.join("srv.py"),
        r#"
import http.server, os, socketserver, sys
port = int(os.environ.get("PORT", "8000"))
role = sys.argv[1]
api_internal = os.environ.get("API_INTERNAL", "")
api_port = os.environ.get("API_PORT", "")
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = f"role={role}|path={self.path}|api_internal={api_internal}|api_port={api_port}|self_port={port}".encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args): pass
socketserver.TCPServer.allow_reuse_address = True
with socketserver.TCPServer(("127.0.0.1", port), H) as httpd:
    print(f"READY_{role}_{port}", flush=True)
    httpd.serve_forever()
"#,
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: zeroapp
routing:
  enabled: true
  https: false
  tld: localhost
  port: {proxy_port}
services:
  backend:
    environments:
      local:
        command: "python3 srv.py backend"
        route:
          paths: ["/api", "/socket.io"]
        ready:
          http: "{{{{ url }}}}/api/health"
          timeout: 15s
  frontend:
    environments:
      local:
        command: "python3 srv.py frontend"
        dependsOn: [backend]
        route: true
        env:
          API_INTERNAL: "{{{{ services.backend.internalUrl }}}}"
          API_PORT: "{{{{ services.backend.port }}}}"
        ready:
          http: "{{{{ url }}}}/"
          timeout: 15s
presets:
  local:
    backend: local
    frontend: local
defaultPreset: local
"#
        ),
    )
    .unwrap();

    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    let sock = tmp.path().join("daemon.sock");
    let _daemon_guard = DaemonGuard::for_socket(&sock);

    let start_out = Command::new(runtree_bin())
        .args(["start", "-w", "main", "-p", "local", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(
        start_out.status.success(),
        "start failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_out.stdout),
        String::from_utf8_lossy(&start_out.stderr)
    );
    let start_json: Value = serde_json::from_slice(&start_out.stdout).unwrap();
    let backend_port = start_json["services"]["backend"]["port"].as_u64().unwrap();

    let id = start_json["id"].as_str().unwrap();
    use std::io::{Read as _, Write as _};
    use std::net::TcpStream;
    let fetch = |path: &str| -> String {
        let mut s = TcpStream::connect(format!("127.0.0.1:{proxy_port}")).unwrap();
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {id}.zeroapp.localhost:{proxy_port}\r\nConnection: close\r\n\r\n"
        );
        s.write_all(req.as_bytes()).unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        resp
    };

    let fe_resp = fetch("/");
    assert!(fe_resp.contains("role=frontend"), "fe_resp={fe_resp}");
    assert!(
        fe_resp.contains(&format!("api_internal=http://127.0.0.1:{backend_port}")),
        "frontend should receive backend's concrete internalUrl! fe_resp={fe_resp}"
    );
    assert!(
        fe_resp.contains(&format!("api_port={backend_port}")),
        "frontend should receive backend's concrete port! fe_resp={fe_resp}"
    );

    let be_resp = fetch("/api/health");
    assert!(be_resp.contains("role=backend"), "be_resp={be_resp}");
    assert!(be_resp.contains("path=/api/health"), "be_resp={be_resp}");

    let sio_resp = fetch("/socket.io/?EIO=4");
    assert!(sio_resp.contains("role=backend"), "sio_resp={sio_resp}");

    // Segment boundary check: `/api-docs` must fall through to frontend!
    let boundary_resp = fetch("/api-docs");
    assert!(
        boundary_resp.contains("role=frontend"),
        "boundary_resp={boundary_resp}"
    );

    // Verify `status --routes --json` exposes both path routes and catch-all route
    let status_out = Command::new(runtree_bin())
        .args(["status", "--routes", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(status_out.status.success());
    let status_json: Value = serde_json::from_slice(&status_out.stdout).unwrap();
    let routes = status_json["routes"].as_array().unwrap();
    assert_eq!(
        routes.len(),
        3,
        "expected /, /api, /socket.io routes: {routes:?}"
    );
    assert!(
        routes
            .iter()
            .any(|r| r["pathPrefix"] == "/api" && r["serviceId"] == "backend")
    );
    assert!(
        routes
            .iter()
            .any(|r| r["pathPrefix"] == "/socket.io" && r["serviceId"] == "backend")
    );
    assert!(
        routes
            .iter()
            .any(|r| r["pathPrefix"].is_null() && r["serviceId"] == "frontend")
    );

    // Verify `runtree env frontend --json` surfaces live loopback ports & URLs
    let env_out = Command::new(runtree_bin())
        .args(["env", "frontend", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(env_out.status.success());
    let env_json: Value = serde_json::from_slice(&env_out.stdout).unwrap();
    assert_eq!(
        env_json["variables"]["RUNTREE_INTERNAL_URL_BACKEND"],
        format!("http://127.0.0.1:{backend_port}")
    );
    assert_eq!(
        env_json["variables"]["RUNTREE_PORT_BACKEND"],
        backend_port.to_string()
    );

    // Clean stop + daemon shutdown
    let stop_out = Command::new(runtree_bin())
        .args(["stop", "-w", "main", "-p", "local", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(stop_out.status.success());

    let daemon_stop = Command::new(runtree_bin())
        .args(["daemon", "stop", "--json"])
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(daemon_stop.status.success());
}

#[test]
fn end_to_end_non_git_explicit_public_routing() {
    let tmp = TempDir::new().unwrap();
    let workspace = tmp.path().join("sandbox-app");
    fs::create_dir_all(&workspace).unwrap();

    let proxy_port = free_port();
    let sock = tmp.path().join("daemon.sock");
    let _daemon_guard = DaemonGuard::for_socket(&sock);

    fs::write(
        workspace.join("srv.py"),
        r#"
import http.server, os, socketserver, sys
port = int(os.environ.get("PORT", "8000"))
role = sys.argv[1]
pub_url = os.environ.get("PUBLIC_APP_URL", "")
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        host = self.headers.get("Host", "")
        xfh = self.headers.get("X-Forwarded-Host", "")
        xfp = self.headers.get("X-Forwarded-Proto", "")
        body = f"role={role}|path={self.path}|host={host}|xfh={xfh}|xfp={xfp}|pub={pub_url}".encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args): pass
socketserver.TCPServer.allow_reuse_address = True
with socketserver.TCPServer(("127.0.0.1", port), H) as httpd:
    print(f"READY_{role}_{port}", flush=True)
    httpd.serve_forever()
"#,
    )
    .unwrap();

    fs::write(
        workspace.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: cloudbox
routing:
  enabled: true
  https: false
  tld: localhost
  port: {proxy_port}
services:
  api:
    environments:
      local:
        command: "python3 srv.py api"
        route:
          paths: ["/api"]
        ready:
          http: "{{{{ url }}}}/api/health"
          timeout: 15s
  web:
    environments:
      local:
        command: "python3 srv.py web"
        dependsOn: [api]
        route: true
        env:
          PUBLIC_APP_URL: "{{{{ url }}}}"
        ready:
          http: "{{{{ url }}}}/"
          timeout: 15s
presets:
  local:
    api: local
    web: local
defaultPreset: local
"#
        ),
    )
    .unwrap();

    // 1. `runtree wt list` cleanly rejects non-git workspace with NOT_A_GIT_REPO
    let wt_out = Command::new(runtree_bin())
        .args(["wt", "list", "--json"])
        .current_dir(&workspace)
        .output()
        .unwrap();
    assert_eq!(wt_out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&wt_out.stdout).contains("NOT_A_GIT_REPO"));

    // Explicit overrides also work outside Git.
    let doc_out = Command::new(runtree_bin())
        .args(["doctor", "--json"])
        .current_dir(&workspace)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .env("RUNTREE_BIND", "0.0.0.0")
        .env(
            "RUNTREE_PUBLIC_URL",
            format!("https://preview-{proxy_port}.example.com"),
        )
        .env("SSH_TTY", "fixture")
        .output()
        .unwrap();
    assert!(
        doc_out.status.success(),
        "doctor failed: {}",
        String::from_utf8_lossy(&doc_out.stdout)
    );
    let doc_json: Value = serde_json::from_slice(&doc_out.stdout).unwrap();
    assert_eq!(doc_json["healthy"], true);
    assert_eq!(doc_json["isGitRepo"], false);
    assert!(doc_json["runtime"].get("provider").is_none());
    assert_eq!(doc_json["runtime"]["effectiveBind"], "0.0.0.0");
    assert_eq!(
        doc_json["runtime"]["publicUrl"],
        format!("https://preview-{proxy_port}.example.com")
    );

    //    `ready.http: "{{ url }}/api/health"` resolves to `https://preview-<port>.example.com/api/health`
    //    and MUST pass locally via container-safe local proxy rewrite without external DNS!
    let start_out = Command::new(runtree_bin())
        .args(["start", "--json"])
        .current_dir(&workspace)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .env("RUNTREE_BIND", "0.0.0.0")
        .env(
            "RUNTREE_PUBLIC_URL",
            format!("https://preview-{proxy_port}.example.com"),
        )
        .env("SSH_TTY", "fixture")
        .output()
        .unwrap();
    assert!(
        start_out.status.success(),
        "cloud start failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_out.stdout),
        String::from_utf8_lossy(&start_out.stderr)
    );

    // 4. External cloud Host header routes `/` -> web and `/api/health` -> api on the SAME port,
    //    rewriting upstream Host -> localhost:<target_port> (zero Vite allowedHosts errors)!
    use std::io::{Read as _, Write as _};
    use std::net::TcpStream;
    let ext_host = format!("preview-{proxy_port}.example.com");
    let fetch_ext = |path: &str| -> String {
        let mut s = TcpStream::connect(format!("127.0.0.1:{proxy_port}")).unwrap();
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {ext_host}\r\nX-Forwarded-Proto: https\r\nConnection: close\r\n\r\n"
        );
        s.write_all(req.as_bytes()).unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        resp
    };

    let web_resp = fetch_ext("/");
    assert!(web_resp.contains("role=web"), "web_resp={web_resp}");
    assert!(
        web_resp.contains("host=localhost:"),
        "upstream Host must be rewritten: {web_resp}"
    );
    assert!(
        web_resp.contains(&format!("xfh={ext_host}")),
        "web_resp={web_resp}"
    );
    assert!(web_resp.contains("xfp=https"), "web_resp={web_resp}");
    assert!(
        web_resp.contains(&format!("pub=https://{ext_host}")),
        "web env PUBLIC_APP_URL should receive cloud preview URL: {web_resp}"
    );

    let api_resp = fetch_ext("/api/health");
    assert!(api_resp.contains("role=api"), "api_resp={api_resp}");
    assert!(api_resp.contains("host=localhost:"), "api_resp={api_resp}");

    // No browser launch over SSH.
    let open_out = Command::new(runtree_bin())
        .args(["open", "web", "--json"])
        .current_dir(&workspace)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .env("RUNTREE_BIND", "0.0.0.0")
        .env(
            "RUNTREE_PUBLIC_URL",
            format!("https://preview-{proxy_port}.example.com"),
        )
        .env("SSH_TTY", "fixture")
        .output()
        .unwrap();
    assert!(open_out.status.success());
    let open_json: Value = serde_json::from_slice(&open_out.stdout).unwrap();
    assert_eq!(open_json["headless"], true);
    assert_eq!(open_json["opened"]["url"], format!("https://{ext_host}"));

    // 6. Clean stop & daemon shutdown
    let stop_out = Command::new(runtree_bin())
        .args(["stop", "--json"])
        .current_dir(&workspace)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .env("RUNTREE_BIND", "0.0.0.0")
        .env(
            "RUNTREE_PUBLIC_URL",
            format!("https://preview-{proxy_port}.example.com"),
        )
        .env("SSH_TTY", "fixture")
        .output()
        .unwrap();
    assert!(stop_out.status.success());

    let daemon_stop = Command::new(runtree_bin())
        .args(["daemon", "stop", "--json"])
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(daemon_stop.status.success());
}

#[test]
fn end_to_end_worktree_db_isolation_named_tcp_ports_hooks_and_foreground_mode() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    let hook_log = tmp.path().join("hooks.log");
    let sock = tmp.path().join("daemon.sock");
    let _daemon_guard = DaemonGuard::for_socket(&sock);
    let home = tmp.path().join("runtree-home");
    fs::create_dir_all(&home).unwrap();

    // Minimal TCP mock DB server binding the dynamically allocated named port
    fs::write(
        repo.join("tcp_db.py"),
        r#"
import os, socket, sys
port = int(sys.argv[1])
s = socket.socket()
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(("127.0.0.1", port))
s.listen(5)
print(f"DB_READY_PORT={port}", flush=True)
while True:
    conn, _ = s.accept()
    conn.close()
"#,
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: isoapp
routing:
  enabled: false
worktree:
  preRemove:
    - "echo REMOVE:{{{{ worktree.slug }}}}:{{{{ worktree.dbSlug }}}}:{{{{ worktree.slot }}}} >> '{}'"
services:
  pgmock:
    environments:
      local:
        command: "python3 tcp_db.py {{{{ ports.db }}}}"
        ports: [db]
        ready:
          tcp: "127.0.0.1:{{{{ ports.db }}}}"
          timeout: 15s
  worker:
    environments:
      local:
        command: "sh -c 'echo WORKER_DB=$DATABASE_URL && sleep 30'"
        dependsOn: [pgmock]
        env:
          DATABASE_URL: "postgresql://pg:pg@127.0.0.1:{{{{ services.pgmock.ports.db }}}}/{{{{ project }}}}_{{{{ worktree.dbSlug }}}}"
presets:
  local:
    pgmock: local
    worker: local
defaultPreset: local
"#,
            hook_log.display()
        ),
    )
    .unwrap();

    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    // Create worktree and exercise the removal hook below.
    let wt_new = Command::new(runtree_bin())
        .args(["wt", "new", "feat/auth-db", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &home)
        .output()
        .unwrap();
    assert!(
        wt_new.status.success(),
        "wt new failed: stdout={} stderr={}",
        String::from_utf8_lossy(&wt_new.stdout),
        String::from_utf8_lossy(&wt_new.stderr)
    );

    // 2. Start `feat-auth-db` in `--foreground` mode, verify live TCP port in `runtree env`,
    //    verify `[pgmock]` and `[worker]` logs stream, then stop cleanly via SIGTERM!
    use std::io::BufRead as _;
    use std::process::Stdio;
    let mut raw_fg = Command::new(runtree_bin())
        .args(["start", "--foreground", "-w", "feat-auth-db", "-p", "local"])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &home)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let fg_stdout_pipe = raw_fg.stdout.take().unwrap();
    let fg_child = ChildGuard::new(raw_fg);
    let fg_captured = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let fg_captured_bg = std::sync::Arc::clone(&fg_captured);
    let fg_reader = std::thread::spawn(move || {
        let mut reader = std::io::BufReader::new(fg_stdout_pipe);
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap_or(0) > 0 {
            fg_captured_bg.lock().unwrap().push_str(&line);
            line.clear();
        }
    });

    let mut live_db_port: Option<String> = None;
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(200));
        let env_out = Command::new(runtree_bin())
            .args([
                "env",
                "worker",
                "-w",
                "feat-auth-db",
                "-p",
                "local",
                "--json",
            ])
            .current_dir(&repo)
            .env("RUNTREE_HOME", &home)
            .env("RUNTREE_DAEMON_SOCKET", &sock)
            .output()
            .unwrap();
        if env_out.status.success()
            && let Ok(v) = serde_json::from_slice::<Value>(&env_out.stdout)
            && let Some(p) = v["variables"]["RUNTREE_PORT_PGMOCK_DB"].as_str()
            && p.chars().all(|c| c.is_ascii_digit())
            && !p.is_empty()
        {
            assert_eq!(
                v["variables"]["DATABASE_URL"],
                format!("postgresql://pg:pg@127.0.0.1:{p}/isoapp_feat_auth_db")
            );
            live_db_port = Some(p.to_string());
            break;
        }
    }
    let live_port = live_db_port.expect("expected live allocated TCP port for pgmock");

    let expected_pg = format!("DB_READY_PORT={live_port}");
    let expected_worker =
        format!("WORKER_DB=postgresql://pg:pg@127.0.0.1:{live_port}/isoapp_feat_auth_db");
    for _ in 0..75 {
        let seen = fg_captured.lock().unwrap().clone();
        if seen.contains(&expected_pg) && seen.contains(&expected_worker) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let _ = Command::new("kill")
        .args(["-TERM", &fg_child.id().to_string()])
        .status();
    let fg_out = fg_child.take().wait_with_output().unwrap();
    let _ = fg_reader.join();
    let fg_stdout = fg_captured.lock().unwrap().clone();
    assert!(
        fg_out.status.success(),
        "foreground SIGTERM should exit 0, got {:?}: stdout={} stderr={}",
        fg_out.status.code(),
        fg_stdout,
        String::from_utf8_lossy(&fg_out.stderr)
    );
    assert!(
        fg_stdout.contains(&expected_pg),
        "foreground stdout missing pgmock log: {fg_stdout}"
    );
    assert!(
        fg_stdout.contains(&expected_worker),
        "foreground stdout missing worker log: {fg_stdout}"
    );

    // 3. Remove worktree `feat-auth-db` -> verifies templated `preRemove` cleanup hook runs!
    let wt_rm = Command::new(runtree_bin())
        .args(["wt", "rm", "feat-auth-db", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &home)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(
        wt_rm.status.success(),
        "wt rm failed: stdout={} stderr={}",
        String::from_utf8_lossy(&wt_rm.stdout),
        String::from_utf8_lossy(&wt_rm.stderr)
    );
    let log_after_rm = fs::read_to_string(&hook_log).unwrap();
    assert!(
        log_after_rm.contains("REMOVE:feat-auth-db:feat_auth_db:1"),
        "expected templated preRemove output, got: {log_after_rm}"
    );

    // 4. Clean daemon shutdown
    let daemon_stop = Command::new(runtree_bin())
        .args(["daemon", "stop", "--json"])
        .env("RUNTREE_HOME", &home)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(daemon_stop.status.success());
}

#[test]
fn docs_schema_list_per_def_and_compact_lookup() {
    let full = Command::new(runtree_bin())
        .args(["docs", "--schema"])
        .output()
        .unwrap();
    assert!(full.status.success());

    let list_out = Command::new(runtree_bin())
        .args(["docs", "--schema", "list"])
        .output()
        .unwrap();
    assert!(list_out.status.success());
    let list_json: Value = serde_json::from_slice(&list_out.stdout).unwrap();
    let defs = list_json["definitions"].as_array().unwrap();
    assert!(defs.iter().any(|d| d == "ServiceConfig"));
    assert!(defs.iter().any(|d| d == "ServiceRouteObject"));

    let compact_out = Command::new(runtree_bin())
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

    let missing_out = Command::new(runtree_bin())
        .args(["docs", "--schema", "NoSuchDef", "--json"])
        .output()
        .unwrap();
    assert_eq!(missing_out.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&missing_out.stdout).contains("DEF_NOT_FOUND"));
}

#[test]
fn doctor_checks_only_effective_routes_and_never_skips_for_managed_services() {
    let repo = TempDir::new().unwrap();
    let state = repo.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy = occupied.local_addr().unwrap().port();
    let port = free_port();
    install_loopback_server(repo.path());
    fs::write(
        repo.path().join("runtree.yaml"),
        format!(
            r#"
version: 1
project: diagnostic
routing: {{ port: {proxy}, https: true }}
prerequisites:
  gated: {{ file: absent, skipIfReused: shared }}
services:
  shared:
    environments:
      local:
        scope: repository
        command: python3 loopback.py {port}
        reuseExternal: {{ port: {port}, matchCwd: false }}
        ready: {{ tcp: "127.0.0.1:{port}" }}
  web:
    environments:
      other: {{ command: "sleep 30", route: true }}
presets:
  local:
    shared: local
  other:
    web: other
defaultPreset: local
"#
        ),
    )
    .unwrap();
    cli_json(repo.path(), &state, &["start"], 0);
    let doc = cli_json(repo.path(), &state, &["doctor", "--services"], 1);
    assert_eq!(doc["checks"]["routingProxy"]["checked"], false);
    assert!(doc["checks"]["tls"].is_null());
    assert_eq!(doc["checks"]["prerequisites"][0]["ok"], false);
}

#[test]
fn compact_doctor_distinguishes_configuration_inputs_and_scoped_prerequisites() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let doctor = |exit| cli_json(repo, &state, &["doctor", "--services", "--compact"], exit);
    let path = repo.join("runtree.yaml");
    fs::write(&path, "services: [").unwrap();
    assert_eq!(doctor(1)["failures"][0]["code"], "CONFIG_PARSE_ERROR");
    fs::write(
        &path,
        r#"
version: 1
project: checks
services:
  datastore:
    environments:
      test:
        exports: {region: local}
        envFiles: [{path: .env.test, required: true}]
        prerequisites:
          session:
            description: Sign in required
            command: "test -e authenticated"
            hint: "example login"
          tooling:
            file: optional-tool
            required: false
      remote:
        url: https://example.test
        prerequisites:
          unrelated: {command: "touch unexpected"}
presets: {dev: {datastore: test}, other: {datastore: remote}}
defaultPreset: dev
"#,
    )
    .unwrap();
    let missing = doctor(1);
    assert_eq!(missing["failures"][0]["code"], "REQUIRED_ENV_FILE_MISSING");
    assert!(
        missing["failures"][0]["hint"]
            .as_str()
            .unwrap()
            .contains(".env.test")
    );
    fs::write(repo.join(".env.test"), "TOKEN=never-return-this").unwrap();
    let failed = doctor(1);
    assert_eq!(failed["validPresets"], 2);
    assert_eq!(failed["ok"], false);
    assert_eq!(failed["failures"][0]["selection"], "datastore=test");
    assert_eq!(failed["failures"][0]["check"], "datastore.session");
    assert_eq!(failed["nextActions"][0], "example login");
    assert!(!failed.to_string().contains("never-return-this"));
    fs::write(repo.join("authenticated"), "").unwrap();
    let healthy = doctor(0);
    assert_eq!(healthy["ok"], true);
    assert_eq!(healthy["failures"], serde_json::json!([]));
    assert_eq!(healthy["warnings"][0]["check"], "datastore.tooling");
    assert!(healthy.get("checks").is_none());
    assert!(!repo.join("unexpected").exists());
}

#[test]
fn service_script_path_is_relative_to_the_service_directory() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let script = root.join("nested/scripts/run preview");
    fs::create_dir_all(script.parent().unwrap()).unwrap();
    fs::write(
        &script,
        "#!/bin/sh\nprintf '%s' \"$1\" > observed\nexec sleep 30\n",
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        root.join("runtree.yaml"),
        r#"
version: 1
project: sample
services:
  app:
    environments:
      local:
        dir: nested
        command: '"scripts/run preview" "two words"'
        ready: {command: "test -s observed", timeout: 3s}
"#,
    )
    .unwrap();
    cli_json(
        root,
        &state,
        &["doctor", "--services", "--select", "app=local"],
        0,
    );
    let live = cli_json(root, &state, &["start", "app=local"], 0);
    assert_eq!(
        fs::read_to_string(root.join("nested/observed")).unwrap(),
        "two words"
    );
    cli_json(
        root,
        &state,
        &["stop", "--id", live["id"].as_str().unwrap()],
        0,
    );
}

#[test]
fn doctor_explains_pending_preparation_without_running_it() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    run_git(root, &["init", "-q"]);
    let state = root.join("state");
    fs::write(
        root.join("runtree.yaml"),
        r#"
version: 1
project: sample
tasks:
  assemble: {command: "touch runner && chmod +x runner"}
services:
  app:
    environments:
      local: {command: "./runner", prepare: [assemble], dependsOn: [data]}
  data:
    environments:
      remote: {exports: {value: example}}
"#,
    )
    .unwrap();
    let args = [
        "doctor",
        "--services",
        "--select",
        "app=local",
        "--select",
        "data=remote",
        "--compact",
    ];
    let before = cli_json(root, &state, &args, 1);
    let failure = &before["failures"][0];
    assert_eq!(failure["code"], "SERVICE_PREFLIGHT");
    let hint = failure["hint"].as_str().unwrap();
    assert!(hint.contains("assemble") && hint.contains("runtree wt setup"));
    assert!(hint.contains("app=local") && hint.contains("data=remote"));
    assert!(!root.join("runner").exists());
    cli_json(
        root,
        &state,
        &["wt", "setup", "app=local", "data=remote"],
        0,
    );
    assert!(root.join("runner").exists());
    assert_eq!(cli_json(root, &state, &args, 0)["ok"], true);
}

#[test]
fn doctor_inspects_the_actual_runner_and_leaves_shell_scripts_opaque() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    fs::create_dir(root.join("tools")).unwrap();
    let tool = root.join("tools/runner");
    fs::write(&tool, "#!/bin/sh\ntouch ../ran\n").unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        root.join("runtree.yaml"),
        r#"version: 1
project: inspection
services:
  app:
    environments:
      local:
        command: |
          if touch ran; then
            ./missing
          fi
          exec ./serve
  jobs:
    environments:
      local:
        command: ./unused
        splits: [{name: worker, dir: tools, command: ./runner, run: true}]
"#,
    )
    .unwrap();
    let result = cli_json(
        root,
        &state,
        &["doctor", "--services", "--select", "app=local,jobs=local"],
        0,
    );
    let checks = result["checks"]["services"].as_array().unwrap();
    let check = |id: &str| checks.iter().find(|s| s["service"] == id).unwrap();
    assert_eq!(check("app")["binary"], "/bin/sh");
    assert!(
        check("app")["hint"]
            .as_str()
            .unwrap()
            .contains("interpreter only")
    );
    assert_eq!(check("jobs")["binary"], "./runner");
    assert!(!root.join("ran").exists());
}

#[test]
fn doctor_services_checks_paths_without_running_tools() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let fake_bin = tmp.path().join("fake-bin");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&fake_bin).unwrap();

    let broken_pnpm = fake_bin.join("pnpm");
    fs::write(
        &broken_pnpm,
        "#!/bin/sh\necho 'Error: Cannot find module corepack (MODULE_NOT_FOUND)' >&2\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(&broken_pnpm, fs::Permissions::from_mode(0o755)).unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: preflight-demo
routing:
  enabled: false
services:
  good:
    environments:
      local:
        command: "sh -c 'sleep 10'"
  broken:
    environments:
      local:
        command: "pnpm dev"
  missing:
    environments:
      local:
        command: "definitely-not-installed-bin-9999 serve"
presets:
  local:
    good: local
    broken: local
    missing: local
defaultPreset: local
"#,
    )
    .unwrap();

    let custom_path = format!(
        "{}:{}",
        fake_bin.display(),
        std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into())
    );
    let doc_out = Command::new(runtree_bin())
        .args(["doctor", "--services", "--json"])
        .current_dir(&repo)
        .env("PATH", &custom_path)
        .output()
        .unwrap();
    // Only the missing executable fails; the installed executable must not run.
    assert!(!doc_out.status.success());
    let doc_json: Value = serde_json::from_slice(&doc_out.stdout).unwrap();
    assert_eq!(doc_json["healthy"], false);
    let svcs = doc_json["checks"]["services"].as_array().unwrap();
    assert_eq!(svcs.len(), 3);

    let good = svcs.iter().find(|s| s["service"] == "good").unwrap();
    assert_eq!(good["ok"], true);

    let broken = svcs.iter().find(|s| s["service"] == "broken").unwrap();
    assert_eq!(broken["ok"], true);
    assert!(broken.get("version").is_none());

    let missing = svcs.iter().find(|s| s["service"] == "missing").unwrap();
    assert_eq!(missing["ok"], false);
    assert!(
        missing["error"].as_str().unwrap().contains("not found"),
        "expected not found in missing error: {missing}"
    );
}

#[test]
fn state_dir_caller_path_passthrough_failfast_and_dead_pane_cleanup() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state_dir = tmp.path().join("custom-state");
    let _daemon_guard = DaemonGuard::for_state_dir(&state_dir);
    let custom_bin = tmp.path().join("custom-bin");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&custom_bin).unwrap();

    // Custom binary ONLY added to the second client invocation's PATH (never in daemon's initial PATH!)
    let runner_bin = custom_bin.join("runtree-e2e-custom-bin");
    fs::write(
        &runner_bin,
        "#!/bin/sh\necho CUSTOM_BIN_OK PASSTHROUGH=$MY_CUSTOM_FLAG\nsleep 30\n",
    )
    .unwrap();
    fs::set_permissions(&runner_bin, fs::Permissions::from_mode(0o755)).unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: v3-e2e
routing:
  enabled: false
services:
  keeper:
    environments:
      local:
        command: "sh -c 'echo KEEPER_UP && sleep 30'"
  runner:
    environments:
      local:
        command: "runtree-e2e-custom-bin"
  crasher:
    environments:
      local:
        command: "sh -c 'echo Error: command not found >&2; exit 127'"
        restart: on-failure
        maxRestarts: 5
        ready:
          tcp: "127.0.0.1:1"
          timeout: 15s
presets:
  local:
    keeper: local
    runner: local
    crasher: local
defaultPreset: local
"#,
    )
    .unwrap();

    // 1. Spawn persistent daemon via `--state-dir` WITHOUT custom_bin on PATH
    let start_keeper = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "keeper=local",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        start_keeper.status.success(),
        "keeper start failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_keeper.stdout),
        String::from_utf8_lossy(&start_keeper.stderr)
    );
    assert!(
        state_dir.join("daemon.sock").exists(),
        "daemon socket should live inside --state-dir"
    );

    // 2. Start `runner` against the ALREADY-RUNNING daemon with custom PATH + `--env-passthrough`
    let augmented_path = format!(
        "{}:{}",
        custom_bin.display(),
        std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into())
    );
    let start_runner = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "runner=local",
            "--env-passthrough",
            "MY_CUSTOM_FLAG",
            "--json",
        ])
        .current_dir(&repo)
        .env("PATH", &augmented_path)
        .env("MY_CUSTOM_FLAG", "hello_from_cli")
        .output()
        .unwrap();
    assert!(
        start_runner.status.success(),
        "runner start failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_runner.stdout),
        String::from_utf8_lossy(&start_runner.stderr)
    );
    // The PTY reader can publish the first line after `start` returns.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let logs = cli_json(&repo, &state_dir, &["logs", "runner"], 0);
        if logs
            .to_string()
            .contains("CUSTOM_BIN_OK PASSTHROUGH=hello_from_cli")
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "expected caller PATH + env passthrough across persistent daemon, got: {logs}"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    let conflict = cli_json(&repo, &state_dir, &["start", "runner=local"], 5);
    assert_eq!(conflict["error"]["code"], "SERVICE_CONFIG_CHANGED");
    assert!(
        conflict["error"]["details"]["changedFields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|k| k == "callerPath")
    );
    assert!(!conflict.to_string().contains("hello_from_cli"));

    // 3. Start `crasher` (restart: on-failure, maxRestarts: 5) -> must fail fast (< 4s) with exit 7 + doctor hint!
    let t0 = std::time::Instant::now();
    let start_crasher = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "crasher=local",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    let elapsed = t0.elapsed();
    assert_eq!(
        start_crasher.status.code(),
        Some(7),
        "expected exit 7 (SERVICE_EXITED), got {:?}: {}",
        start_crasher.status.code(),
        String::from_utf8_lossy(&start_crasher.stdout)
    );
    assert!(
        elapsed < std::time::Duration::from_secs(4),
        "crasher should fail fast instead of burning 5 retries (took {elapsed:?})"
    );
    let crash_json: Value = serde_json::from_slice(&start_crasher.stdout).unwrap();
    assert_eq!(crash_json["error"]["code"], "SERVICE_EXITED");
    assert!(
        crash_json["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("runtree doctor --services"),
        "expected doctor --services hint, got: {crash_json}"
    );

    // The failed start rolls back its own panes. Stop both independent live runs.
    cli_json(&repo, &state_dir, &["stop", "keeper"], 0);
    let stop_live = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "runner",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(stop_live.status.success());

    let stop_all = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "--all",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(stop_all.status.success());
    let stop_all_json: Value = serde_json::from_slice(&stop_all.stdout).unwrap();
    let stopped_list = stop_all_json["stopped"].as_array().unwrap();
    assert!(stopped_list.is_empty(), "{stop_all_json}");
    assert_eq!(
        cli_json(&repo, &state_dir, &["daemon", "status"], 0)["daemon"]["paneCount"],
        0
    );

    // 5. Clean daemon shutdown inside `--state-dir`
    let daemon_stop = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "daemon",
            "stop",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(daemon_stop.status.success());
}

#[test]
fn end_to_end_rich_ready_json_verify_smoke_task_file_logs_grep_and_init_diff() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state_dir = tmp.path().join("state");
    let _daemon_guard = DaemonGuard::for_state_dir(&state_dir);
    let scripts_dir = repo.join("scripts");
    fs::create_dir_all(&scripts_dir).unwrap();

    let proxy_port = free_port();
    let ready_flag = tmp.path().join("page_healthy");
    let task_marker = tmp.path().join("file_task_ran");

    // Task backed by `file:` (non-executable .sh dispatched cleanly with zero YAML quoting!)
    fs::write(
        scripts_dir.join("setup.sh"),
        format!(
            "echo \"FILE_TASK_OK project=$RUNTREE_PROJECT\" > '{}'\n",
            task_marker.display()
        ),
    )
    .unwrap();

    // Test server returning rich JSON on `/api/health` and an initially broken `/` page
    fs::write(
        repo.join("app.py"),
        format!(
            r#"
import http.server, os, socketserver
port = int(os.environ.get("PORT", "8000"))
flag_path = {flag:?}
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/api/health":
            body = b'{{"status":"ok","info":{{"database":{{"status":"up"}}}}}}'
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
        elif os.path.exists(flag_path):
            body = b"<html>APP_HEALTHY_OK</html>"
            self.send_response(200)
            self.send_header("Content-Type", "text/html")
        else:
            body = b"<html>Something went wrong: missing migration</html>"
            self.send_response(200)
            self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args): pass
print("\x1b[31mERROR migration table missing\x1b[0m", flush=True)
print("\x1b[32mINFO server listening cleanly\x1b[0m", flush=True)
socketserver.TCPServer.allow_reuse_address = True
with socketserver.TCPServer(("127.0.0.1", port), H) as httpd:
    httpd.serve_forever()
"#,
            flag = ready_flag.to_string_lossy()
        ),
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: v4e2e
routing:
  enabled: true
  https: false
  tld: localhost
  port: {proxy_port}
services:
  app:
    environments:
      local:
        command: "python3 app.py"
        beforeStart: [file-setup]
        route: true
        ready:
          http: "{{{{ internalUrl }}}}/api/health"
          json:
            status: "ok"
            info.database.status: "up"
          timeout: 15s
tasks:
  file-setup:
    envFrom: app
    shell: sh
    file: scripts/setup.sh
  raw-check:
    envFrom: app
    interpolate: false
    command: "python3 -c 'print(\"RAW_LITERAL_${{not_expanded}}\")'"
verify:
  app-home:
    http: "{{{{ services.app.url }}}}/"
    status: 200
    bodyNotContains: "Something went wrong"
presets:
  local:
    app: local
defaultPreset: local
"#
        ),
    )
    .unwrap();

    // 1. `runtree start` passes `file-setup` + `ready.json`, then FAILS `verify.app-home` (exit 6, VERIFY_FAILED)
    //    while keeping `app` running so logs/verify can be inspected immediately!
    let start_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert_eq!(
        start_out.status.code(),
        Some(6),
        "expected exit 6 (VERIFY_FAILED), got {:?}: {}",
        start_out.status.code(),
        String::from_utf8_lossy(&start_out.stdout)
    );
    let start_json: Value = serde_json::from_slice(&start_out.stdout).unwrap();
    assert_eq!(start_json["error"]["code"], "VERIFY_FAILED");
    let failed = &start_json["error"]["details"];
    assert_eq!(
        failed["checks"][0]["failure"]["field"],
        "verify.app-home.bodyNotContains[0]"
    );
    assert_eq!(failed["checks"][0]["failure"]["kind"], "assertion");
    assert_eq!(failed["checks"][0]["httpStatus"], 200);
    let id = failed["id"].as_str().unwrap();
    assert!(
        start_json["error"]["hint"]
            .as_str()
            .unwrap()
            .contains(&format!("--id {id} --check app-home"))
    );
    assert!(
        start_json["error"]["details"]["checks"][0]["error"]
            .as_str()
            .unwrap()
            .contains("Something went wrong")
    );
    assert!(
        fs::read_to_string(&task_marker)
            .unwrap()
            .contains("FILE_TASK_OK project=v4e2e"),
        "file-backed beforeStart task should have executed with RUNTREE_PROJECT"
    );

    // 2. `runtree logs --plain --grep migration` returns ANSI-stripped plain text matching the migration line
    let plain_logs = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "logs",
            "app",
            "--plain",
            "--grep",
            "migration",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(plain_logs.status.success());
    let plain_str = String::from_utf8_lossy(&plain_logs.stdout);
    assert!(
        !plain_str.trim_start().starts_with('{'),
        "logs --plain must emit raw plain text even when piped (not JSON!): {plain_str}"
    );
    assert!(
        plain_str.contains("ERROR migration table missing"),
        "got: {plain_str}"
    );
    assert!(
        !plain_str.contains("\x1b["),
        "plain logs must strip ANSI: {plain_str:?}"
    );
    assert!(
        !plain_str.contains("INFO server listening"),
        "grep should filter non-matching lines: {plain_str}"
    );

    // 3. `runtree logs --grep /listening|migration/i --json` returns structured hoisted `events` with no duplicate `content`
    let json_logs = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "logs",
            "app",
            "--grep",
            "/listening|migration/i",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(json_logs.status.success());
    let logs_v: Value = serde_json::from_slice(&json_logs.stdout).unwrap();
    assert!(logs_v.get("content").is_none());
    assert_eq!(logs_v["service"], "app");
    assert_eq!(logs_v["events"].as_array().unwrap().len(), 2);

    // 4. `runtree run raw-check` executes `interpolate: false` task preserving literal `${not_expanded}`
    let raw_run = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "run",
            "raw-check",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(raw_run.status.success());
    let raw_v: Value = serde_json::from_slice(&raw_run.stdout).unwrap();
    assert_eq!(raw_v["output"], "RAW_LITERAL_${not_expanded}");

    // 5. Flip the page healthy and run `runtree verify --json` -> exits 0!
    fs::write(&ready_flag, "ok").unwrap();
    let verify_ok = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "verify",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        verify_ok.status.success(),
        "verify should pass after fixing page: {}",
        String::from_utf8_lossy(&verify_ok.stdout)
    );
    let verify_v: Value = serde_json::from_slice(&verify_ok.stdout).unwrap();
    assert_eq!(verify_v["passed"], 1);
    assert_eq!(verify_v["failed"], 0);

    // 6. `runtree init --agents-only --force --yes --json` reports `created` then `unchanged`
    let init1 = Command::new(runtree_bin())
        .args(["init", "--agents-only", "--force", "--yes", "--json"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(init1.status.success());
    let init1_v: Value = serde_json::from_slice(&init1.stdout).unwrap();
    assert_eq!(init1_v["changes"][0]["status"], "created");

    let init2 = Command::new(runtree_bin())
        .args(["init", "--agents-only", "--force", "--yes", "--json"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(init2.status.success());
    let init2_v: Value = serde_json::from_slice(&init2.stdout).unwrap();
    assert_eq!(init2_v["changes"][0]["status"], "unchanged");

    // 7. Clean stop & daemon shutdown
    let stop_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "--all",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(stop_out.status.success());
    let daemon_stop = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "daemon",
            "stop",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(daemon_stop.status.success());
}

#[test]
fn end_to_end_v5_inline_shell_tasks_run_set_dry_run_compact_would_reuse_no_reuse_and_doc_sections()
{
    use std::net::TcpListener;

    // 1. `runtree docs --section list` & `--section routing` & invalid section
    let list_out = Command::new(runtree_bin())
        .args(["docs", "--section", "list", "--json"])
        .output()
        .unwrap();
    assert!(list_out.status.success());
    let list_v: Value = serde_json::from_slice(&list_out.stdout).unwrap();
    let sections = list_v["sections"].as_array().unwrap();
    assert!(sections.iter().any(|s| s == "routing"));
    assert!(sections.iter().any(|s| s == "tasks"));

    let sec_out = Command::new(runtree_bin())
        .args(["docs", "--section", "routing"])
        .output()
        .unwrap();
    assert!(sec_out.status.success());
    let sec_str = String::from_utf8_lossy(&sec_out.stdout);
    assert!(sec_str.contains("route.paths"));
    assert!(!sec_str.contains("Semantic Exit Codes"));

    let bad_sec = Command::new(runtree_bin())
        .args(["docs", "--section", "does-not-exist", "--json"])
        .output()
        .unwrap();
    assert_eq!(bad_sec.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&bad_sec.stdout).contains("SECTION_NOT_FOUND"));

    // 2. Repo with `.env`, top-level `env:`, inline `shell: python3 -c` multiline task,
    //    and a `scope: repository` service whose detect port is externally bound!
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state_dir = tmp.path().join("state");
    let _daemon_guard = DaemonGuard::for_state_dir(&state_dir);
    fs::create_dir_all(&repo).unwrap();

    // Hold an external TCP listener to simulate already-running Postgres/Redis
    let ext_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let ext_port = ext_listener.local_addr().unwrap().port();
    let marker = tmp.path().join("no_reuse_ran");

    fs::write(
        repo.join(".env"),
        "UNUSED_DOTENV_A=aaa\nUNUSED_DOTENV_B=bbb\nAPP_URL=http://localhost:3000\nCORS_ORIGIN=http://localhost:3000/?key=private-marker\n",
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: v5e2e
routing:
  enabled: true
  https: false
  tld: localhost
  port: 1356
services:
  infra:
    environments:
      local:
        envFiles: [.env]
        command: "sh -c 'echo RAN_OWN_CMD > \"{marker}\" && sleep 20'"
        scope: repository
        reuseExternal:
          port: {ext_port}
          matchCwd: false
  web:
    environments:
      local:
        envFiles: [.env]
        command: "sh -c 'sleep 20'"
        route: true
        env:
          APP_URL: "{{{{ url }}}}"
          REDIS_DB: "{{{{ worktree.slot % 16 }}}}"
tasks:
  inline-py:
    envFrom: web
    shell: python3 -c
    interpolate: false
    command: |
      import os
      db = os.environ.get("SCRATCH_DB", "missing")
      print("INLINE_PY_OK db=" + db + " literal=${{keep}} quotes='a'\"b\"")
presets:
  local:
    infra: local
    web: local
defaultPreset: local
"#,
            marker = marker.display(),
            ext_port = ext_port,
        ),
    )
    .unwrap();

    // 3. `runtree start --dry-run --compact --json`:
    //    omits inherited env values and flags infra `wouldReuse`!
    let dry_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--dry-run",
            "--compact",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert_eq!(
        dry_out.status.code(),
        Some(0),
        "expected exit 0 dry-run: {}",
        String::from_utf8_lossy(&dry_out.stdout)
    );
    let dry_v: Value = serde_json::from_slice(&dry_out.stdout).unwrap();
    assert_eq!(dry_v["compact"], true);
    assert_eq!(dry_out.stdout.iter().filter(|&&b| b == b'\n').count(), 1);
    assert_eq!(dry_v["verify"]["count"], 0);
    assert!(dry_v.get("runtreeEnv").is_none());
    assert!(!dry_v.to_string().contains("private-marker"));
    let web_svc = &dry_v["services"]["web"];
    assert!(web_svc["url"].is_string());
    for field in ["env", "command", "route"] {
        assert!(web_svc.get(field).is_none());
    }
    let full = cli_json(&repo, &state_dir, &["start", "--dry-run"], 0);
    assert_eq!(full["id"], dry_v["id"]);
    assert_eq!(full["services"]["web"]["env"]["APP_URL"], web_svc["url"]);
    assert!(full["services"]["web"]["command"].is_string());
    assert!(full["services"]["web"]["route"].is_object());

    let infra_svc = &dry_v["services"]["infra"];
    assert_eq!(infra_svc["wouldReuse"], true);
    assert_eq!(infra_svc["ownership"], "external");

    // 4. `runtree run inline-py --set SCRATCH_DB=throwaway_db --json` runs inline python3 with ZERO extra files!
    let run_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "run",
            "inline-py",
            "--set",
            "SCRATCH_DB=throwaway_db",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        run_out.status.success(),
        "inline-py task failed: stdout={} stderr={}",
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&run_out.stderr)
    );
    let run_v: Value = serde_json::from_slice(&run_out.stdout).unwrap();
    assert_eq!(
        run_v["output"],
        "INLINE_PY_OK db=throwaway_db literal=${keep} quotes='a'\"b\""
    );

    // 5. Explicitly start infra's own command instead of reusing the listener.
    let start_no_reuse = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "infra=local",
            "--no-external-reuse",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        start_no_reuse.status.success(),
        "start --no-external-reuse failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_no_reuse.stdout),
        String::from_utf8_lossy(&start_no_reuse.stderr)
    );
    let start_v: Value = serde_json::from_slice(&start_no_reuse.stdout).unwrap();
    assert_eq!(start_v["services"]["infra"]["action"], "started");
    std::thread::sleep(std::time::Duration::from_millis(250));
    assert!(
        marker.is_file(),
        "--no-external-reuse should have executed infra's own command"
    );

    drop(ext_listener);
    let stop_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "--all",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(stop_out.status.success());
    let daemon_stop = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "daemon",
            "stop",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(daemon_stop.status.success());
}

#[test]
fn e2e_v6_schema_aliases_staging_doctor_tcp_probes_and_after_ready() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("v6-repo");
    let state_dir = tmp.path().join("state");
    let _daemon_guard = DaemonGuard::for_state_dir(&state_dir);
    fs::create_dir_all(repo.join("apps/server")).unwrap();
    fs::create_dir_all(&state_dir).unwrap();

    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    // 1. Schema aliases (`WorktreeConfig` -> `WorktreeHooksConfig`) & fuzzy Did-you-mean suggestion
    let alias_out = Command::new(runtree_bin())
        .args(["docs", "--schema", "WorktreeConfig", "--compact"])
        .output()
        .unwrap();
    assert!(alias_out.status.success());
    let alias_v: Value = serde_json::from_slice(&alias_out.stdout).unwrap();
    assert_eq!(alias_v["definition"], "WorktreeHooksConfig");

    let fuzzy_out = Command::new(runtree_bin())
        .args(["docs", "--schema", "WorktreeConfg", "--json"])
        .output()
        .unwrap();
    assert_eq!(fuzzy_out.status.code(), Some(3));
    let fuzzy_txt = String::from_utf8_lossy(&fuzzy_out.stdout);
    assert!(
        fuzzy_txt.contains("Did you mean: WorktreeHooksConfig"),
        "expected fuzzy suggestion, got: {fuzzy_txt}"
    );

    // 2. Setup repo with mock Redis RESP server, server with `afterReady: [seed]` + `verify:`,
    //    optional missing `.env.qa`, and required missing `.env.staging`!
    let proxy_port = free_port();
    let resp_port = free_port();
    let seed_marker = repo.join("seeded.txt");

    // Local helper module inside apps/server to prove `ready.dir: apps/server` + `ready.envFrom: server` works
    fs::write(
        repo.join("apps/server/probe_helper.py"),
        "import os, sys\nassert os.environ.get('SERVER_PROBE_TOKEN') == 'tok_v6'\nprint('HELPER_OK')\n",
    )
    .unwrap();

    fs::write(
        repo.join("mock_resp.py"),
        format!(
            r#"import socket
s = socket.socket()
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(('127.0.0.1', {resp_port}))
s.listen(8)
while True:
    c, _ = s.accept()
    data = c.recv(64)
    if b'PING' in data:
        c.sendall(b'+PONG\r\n')
    c.close()
"#
        ),
    )
    .unwrap();

    fs::write(
        repo.join("apps/server/api.py"),
        format!(
            r#"import http.server, json, os, socketserver
port = int(os.environ.get('PORT', '8080'))
marker = {marker_repr}
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == '/health':
            self.send_response(200); self.end_headers(); self.wfile.write(b'{{"status":"ok"}}')
        elif self.path == '/seeded':
            ok = os.path.isfile(marker)
            self.send_response(200 if ok else 503); self.end_headers()
            self.wfile.write(json.dumps({{"seeded": ok}}).encode())
    def do_POST(self):
        if self.path == '/seed':
            with open(marker, 'w') as f: f.write('seeded')
            self.send_response(200); self.end_headers(); self.wfile.write(b'{{"ok":true}}')
    def log_message(self, *a): pass
socketserver.TCPServer.allow_reuse_address = True
with socketserver.TCPServer(('127.0.0.1', port), H) as httpd:
    httpd.serve_forever()
"#,
            marker_repr = serde_json::to_string(seed_marker.to_str().unwrap()).unwrap()
        ),
    )
    .unwrap();

    let yaml = format!(
        r#"version: 1
project: v6e2e
routing:
  enabled: true
  port: {proxy_port}
services:
  cache:
    environments:
      local:
        command: "python3 mock_resp.py"
        scope: repository
        reuseExternal: {{ port: {resp_port}, matchCwd: false }}
        ready:
          tcp: "127.0.0.1:{resp_port}"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
          dir: apps/server
          envFrom: server
          command: "python3 probe_helper.py"
          timeout: 15s
  server:
    environments:
      local:
        dir: apps/server
        command: "python3 api.py"
        dependsOn: [cache]
        afterReady: [seed]
        route: true
        env:
          SERVER_PROBE_TOKEN: "tok_v6"
        ready:
          http: "{{{{ internalUrl }}}}/health"
          json: {{ status: "ok" }}
          timeout: 15s
      qa:
        envFiles: [".env.qa"]
        dir: apps/server
        command: "python3 api.py"

        afterReady: [seed]
        route: true
        env:
          SERVER_PROBE_TOKEN: "tok_v6"
        ready:
          http: "{{{{ internalUrl }}}}/health"
          json: {{ status: "ok" }}
          timeout: 15s
      staging:
        confirm: true
        envFiles: [{{"path": ".env.staging", "required": true}}]
        afterReady: []
        dir: apps/server
        command: "python3 api.py"

        route: true
        env:
          SERVER_PROBE_TOKEN: "tok_v6"
        ready:
          http: "{{{{ internalUrl }}}}/health"
          json: {{ status: "ok" }}
          timeout: 15s
tasks:
  seed:
    envFrom: server
    shell: python3 -c
    interpolate: false
    command: |
      import os, urllib.request
      url = os.environ['RUNTREE_INTERNAL_URL_SERVER'] + '/seed'
      req = urllib.request.Request(url, method='POST')
      with urllib.request.urlopen(req) as r:
          assert r.status == 200
          print('SEED_TASK_OK')
verify:
  check-seeded:
    http: "{{{{ services.server.url }}}}/seeded"
    status: 200
    json: {{ seeded: true }}
presets:
  local:
    cache: local
    server: local
  qa:
    server: qa
  staging:
    server: staging
defaultPreset: local
"#
    );
    fs::write(repo.join("runtree.yaml"), yaml).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    // 3. `doctor --json` (default local env): stays healthy: true, flags missing `.env.qa` in `missingEnvFilesByEnv`,
    //    puts non-targeted missing required `.env.staging` in `unconfiguredEnvs` (NOT `envErrorsByEnv`)!
    let doc_local = Command::new(runtree_bin())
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
        doc_local.status.success(),
        "doctor local should be healthy: {}",
        String::from_utf8_lossy(&doc_local.stdout)
    );
    let doc_v: Value = serde_json::from_slice(&doc_local.stdout).unwrap();
    assert_eq!(doc_v["healthy"], true);
    assert_eq!(
        doc_v["checks"]["missingEnvFilesByEnv"]["qa"],
        serde_json::json!([".env.qa"])
    );
    assert_eq!(
        doc_v["checks"]["envErrorsByEnv"],
        serde_json::json!({}),
        "non-targeted staging guard should not pollute envErrorsByEnv: {doc_v}"
    );
    assert_eq!(
        doc_v["checks"]["unconfiguredEnvs"]["staging"]["expectedLocally"],
        serde_json::json!(true),
        "expected staging under unconfiguredEnvs: {doc_v}"
    );
    assert!(
        doc_v["checks"]["unconfiguredEnvs"]["staging"]["message"]
            .as_str()
            .unwrap_or("")
            .contains(".env.staging"),
        "expected staging required env message in unconfiguredEnvs: {doc_v}"
    );

    // 4. `doctor -p staging --json` reports staging under `envErrorsByEnv`,
    //    and `start -p staging --dry-run --json` exits with code 2.
    let doc_stg = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "doctor",
            "-p",
            "staging",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(!doc_stg.status.success());
    let doc_stg_v: Value = serde_json::from_slice(&doc_stg.stdout).unwrap();
    assert_eq!(doc_stg_v["healthy"], false);
    assert!(
        doc_stg_v["checks"]["envErrorsByEnv"]["staging"]
            .as_str()
            .unwrap_or("")
            .contains(".env.staging"),
        "targeted staging check must report in envErrorsByEnv: {doc_stg_v}"
    );

    let dry_stg = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "-p",
            "staging",
            "--dry-run",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert_eq!(dry_stg.status.code(), Some(2));
    let dry_stg_v: Value = serde_json::from_slice(&dry_stg.stdout).unwrap();
    assert_eq!(dry_stg_v["error"]["code"], "REQUIRED_ENV_FILE_MISSING");

    // 5. Live `runtree start -p local --json`:
    //    - `cache` passes `tcpSend: "PING\r\n"` / `tcpExpect: "+PONG"` + `ready.dir: apps/server` + `ready.envFrom: server`!
    //    - `server` passes `ready.http` + `json`, then automatically runs `afterReady: [seed]`!
    //    - `verify.check-seeded` passes because `afterReady` ran BEFORE `verify:`!
    let start_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "-p",
            "local",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        start_out.status.success(),
        "v6 live start failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_out.stdout),
        String::from_utf8_lossy(&start_out.stderr)
    );
    let start_v: Value = serde_json::from_slice(&start_out.stdout).unwrap();
    assert_eq!(start_v["tasksRan"][0]["taskId"], "seed");
    assert_eq!(start_v["verifyResults"][0]["id"], "check-seeded");
    assert_eq!(start_v["verifyResults"][0]["ok"], true);
    assert!(
        seed_marker.is_file(),
        "afterReady seed task should have run"
    );

    let stop_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "--all",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(stop_out.status.success());
    let daemon_stop = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "daemon",
            "stop",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(daemon_stop.status.success());
}

#[test]
fn e2e_v7_workspace_filter_schema_props_plain_logs_tail_and_op_locks() {
    // 1. Compact schema introspection: `--props` and `--field`
    let props_out = Command::new(runtree_bin())
        .args([
            "docs",
            "--schema",
            "EnvironmentConfig",
            "--props",
            "--compact",
        ])
        .output()
        .unwrap();
    assert!(props_out.status.success());
    let props_raw = String::from_utf8_lossy(&props_out.stdout);
    assert!(
        props_raw.len() < 9_500,
        "expected compact --props under 9.5KB, got {} bytes",
        props_raw.len()
    );
    let props_v: Value = serde_json::from_str(&props_raw).unwrap();
    assert_eq!(props_v["definition"], "EnvironmentConfig");
    assert!(
        props_v.get("$defs").is_none(),
        "--props must omit recursive $defs"
    );
    assert!(props_v["properties"].get("ready").is_some());
    assert!(props_v["properties"].get("health").is_some());
    assert!(props_v["properties"].get("envCommand").is_some());

    let fields = Command::new(runtree_bin())
        .args([
            "docs",
            "--schema",
            "environment",
            "--fields-only",
            "--json",
            "--compact",
        ])
        .output()
        .unwrap();
    assert!(fields.status.success());
    assert!(fields.stdout.len() < props_raw.len());
    let raw = String::from_utf8_lossy(&fields.stdout);
    assert!(!raw.contains("\"description\":") && !raw.contains("$defs"));
    let summary: Value = serde_json::from_slice(&fields.stdout).unwrap();
    assert_eq!(summary["ok"], true);
    assert_eq!(summary["definition"], "EnvironmentConfig");
    let props = &summary["fields"];
    assert_eq!(props["command"]["type"], "string");
    assert_eq!(props["exports"]["type"], "map<any>");
    assert_eq!(props["url"]["templates"], "restricted");
    assert_eq!(props["url"]["phase"], "endpoint");
    assert_eq!(props["exportsPatch"]["templates"], "recursive");
    for field in ["exports", "exportsPatch", "envJson", "envJsonPatch"] {
        assert_eq!(props[field]["nestedKeys"], "string");
        assert_eq!(props[field]["collisions"], "lastDeclarationWins");
    }
    assert!(props["env"].get("nestedKeys").is_none());
    assert_eq!(props["envFiles"]["templates"], "paths");
    assert_eq!(props["dir"]["templates"], "no");
    assert_eq!(props["compatibleWith"]["type"], "map<StringOrVec>");
    assert_eq!(props["scope"]["default"], "run");
    assert_eq!(props["inheritEnv"]["default"], false);
    assert_eq!(props["env"]["type"], "map<string>");
    assert_eq!(props["splits"]["type"], "SplitConfig[]");
    assert_eq!(props["ready"]["type"], "ReadyCheckConfig");
    let route = Command::new(runtree_bin())
        .args(["docs", "--schema", "route", "--fields-only"])
        .output()
        .unwrap();
    let table = String::from_utf8_lossy(&route.stdout);
    assert!(table.contains("boolean | ServiceRouteObject"));
    assert!(table.contains("REQUIRED") && table.contains("DEFAULT"));
    assert!(
        table
            .lines()
            .any(|line| line.starts_with("paths ") && line.contains("string[]"))
    );

    let field_out = Command::new(runtree_bin())
        .args([
            "docs",
            "--schema",
            "EnvironmentConfig",
            "--field",
            "ready",
            "--compact",
        ])
        .output()
        .unwrap();
    assert!(field_out.status.success());
    let field_raw = String::from_utf8_lossy(&field_out.stdout);
    assert!(
        field_raw.len() < 4_000,
        "expected compact --field under 4KB, got {} bytes",
        field_raw.len()
    );
    let field_v: Value = serde_json::from_str(&field_raw).unwrap();
    assert_eq!(field_v["field"], "ready");
    assert!(field_v["$defs"].get("ReadyCheckConfig").is_some());
    assert!(
        field_v["$defs"].get("WorktreeHooksConfig").is_none(),
        "--field must include only directly referenced defs"
    );

    // Union definition field lookup (`route` -> `ServiceRouteConfig` -> `ServiceRouteObject.paths`)
    let route_field_out = Command::new(runtree_bin())
        .args(["docs", "--schema", "route", "--field", "paths", "--compact"])
        .output()
        .unwrap();
    assert!(route_field_out.status.success());
    let route_field_v: Value = serde_json::from_slice(&route_field_out.stdout).unwrap();
    assert_eq!(route_field_v["field"], "paths");

    // Missing field returns FIELD_NOT_FOUND with available fields hint
    let bad_field = Command::new(runtree_bin())
        .args([
            "docs",
            "--schema",
            "EnvironmentConfig",
            "--field",
            "nope",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(!bad_field.status.success());
    let bad_field_v: Value = serde_json::from_slice(&bad_field.stdout).unwrap();
    assert_eq!(bad_field_v["error"]["code"], "FIELD_NOT_FOUND");
    assert!(
        bad_field_v["error"]["hint"]
            .as_str()
            .unwrap_or("")
            .contains("ready")
    );

    // 2. Workspace-filter dry-run detection + unrecognized routed service warning + live logs --tail & op locks
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("v7repo");
    let state_dir = tmp.path().join("state");
    let _daemon_guard = DaemonGuard::for_state_dir(&state_dir);
    fs::create_dir_all(repo.join("apps/client")).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    fs::write(
        repo.join("apps/client/package.json"),
        r#"{"name":"@v7/client","scripts":{"dev":"vite"}}"#,
    )
    .unwrap();

    // Simple Python HTTP server that prints 12 lines so we can verify `--plain --tail 3`
    let server_py = repo.join("server.py");
    fs::write(
        &server_py,
        r#"import http.server, os, socketserver, sys
port = int(os.environ['PORT'])
for i in range(1, 13):
    print(f"\x1b[32mLINE_{i:02d}\x1b[0m", flush=True)
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'OK')
    def log_message(self, *a): pass
socketserver.TCPServer.allow_reuse_address = True
with socketserver.TCPServer(('127.0.0.1', port), H) as httpd:
    httpd.serve_forever()
"#,
    )
    .unwrap();

    let proxy_port = free_port();
    let yaml = format!(
        r#"version: 1
project: v7e2e
routing:
  enabled: true
  tld: localhost
  port: {proxy_port}
services:
  client-filter:
    environments:
      filter-dry:
        command: "pnpm --filter ./apps/client run dev"
        route: true
  server:
    environments:
      local:
        command: "python3 server.py"
        route:
          paths: ["/api"]
          link: false
        ready:
          http: "{{{{ internalUrl }}}}/health"
          timeout: 15s
      filter-dry:
        command: "python3 server.py"
        route:
          paths: ["/api"]
          link: false
        ready:
          http: "{{{{ internalUrl }}}}/health"
          timeout: 15s
      slow-start:
        beforeStart: ["slow-prep"]
        command: "python3 server.py"
        route:
          paths: ["/api"]
          link: false
        ready:
          http: "{{{{ internalUrl }}}}/health"
          timeout: 15s
tasks:
  slow-prep:
    command: "sleep 10"
presets:
  local:
    server: local
  filter-dry:
    client-filter: filter-dry
    server: filter-dry
  slow-start:
    server: slow-start
defaultPreset: local
"#
    );
    fs::write(repo.join("runtree.yaml"), yaml).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    // 2a. Dry-run on `filter-dry` detects `vite` through `pnpm --filter ./apps/client run dev`
    //     AND emits the flag-injection runtimeNote on `server` (python3 is not a known dev-server CLI).
    let dry_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "-p",
            "filter-dry",
            "--dry-run",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        dry_out.status.success(),
        "dry-run failed: {}",
        String::from_utf8_lossy(&dry_out.stdout)
    );
    let dry_v: Value = serde_json::from_slice(&dry_out.stdout).unwrap();
    let svcs = &dry_v["services"];
    let cf = &svcs["client-filter"];
    assert_eq!(cf["effectiveCommand"], cf["command"]);
    assert!(cf.get("injectedFlags").is_none());

    // 2b. Start `local`, verify `logs server --plain --tail 3` emits raw plain text (<=3 lines, NOT JSON!)
    let start_ok = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "-p",
            "local",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        start_ok.status.success(),
        "start local failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_ok.stdout),
        String::from_utf8_lossy(&start_ok.stderr)
    );

    let tail_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "logs",
            "server",
            "--plain",
            "--tail",
            "3",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(tail_out.status.success());
    let tail_text = String::from_utf8_lossy(&tail_out.stdout);
    assert!(
        !tail_text.trim_start().starts_with('{'),
        "logs --plain --tail 3 must output raw plain text, got: {tail_text}"
    );
    assert!(
        !tail_text.contains("\x1b["),
        "must strip ANSI escapes: {tail_text:?}"
    );
    let tail_lines: Vec<&str> = tail_text.lines().filter(|l| !l.trim().is_empty()).collect();
    assert!(
        tail_lines.len() <= 3 && tail_lines.iter().any(|l| l.contains("LINE_12")),
        "expected last <=3 lines containing LINE_12, got: {tail_lines:?}"
    );

    // 2c. Start the slow preset in the background, wait until it registers as a pending start,
    //     and call `stop -p slow-start`: `stop` cancels the pending start cleanly (exit 0),
    //     `start` exits 5 with `START_CANCELLED`, and `local` stays active untouched.
    //     (Op-lock `DEPLOYMENT_BUSY` / `holdingOp="start"` is verified in `runtree-daemon`'s
    //     `op_lock_manager_asymmetric_hybrid_and_disconnect_cleanup` unit test.)
    let slow_start_child = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "-p",
            "slow-start",
            "--json",
        ])
        .current_dir(&repo)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();

    // Poll until `slow-start` is visible as a pending `starting` run before cancelling it.
    let mut saw_starting = false;
    for _ in 0..100 {
        let status_out = Command::new(runtree_bin())
            .args([
                "--state-dir",
                state_dir.to_str().unwrap(),
                "status",
                "--active",
                "--compact",
                "--json",
            ])
            .current_dir(&repo)
            .output()
            .unwrap();
        if status_out.status.success()
            && let Ok(v) = serde_json::from_slice::<Value>(&status_out.stdout)
            && let Some(deps) = v["deployments"].as_array()
            && deps
                .iter()
                .any(|d| d["preset"] == "slow-start" && d["starting"] == true)
        {
            saw_starting = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(
        saw_starting,
        "expected `slow-start` to appear in `status --active` with `starting: true`"
    );

    let cancel_stop = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "-p",
            "slow-start",
            "--compact",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        cancel_stop.status.success(),
        "`stop -p slow-start` should cancel the pending start cleanly: stdout={} stderr={}",
        String::from_utf8_lossy(&cancel_stop.stdout),
        String::from_utf8_lossy(&cancel_stop.stderr)
    );
    let cancel_v: Value = serde_json::from_slice(&cancel_stop.stdout).unwrap();
    assert_eq!(cancel_v["ok"], true);
    let server_action = cancel_v["services"]["server"]["action"]
        .as_str()
        .unwrap_or("");
    assert!(
        matches!(server_action, "cancelled" | "stopped"),
        "expected cancelled/stopped service action: {cancel_v}"
    );
    assert_eq!(
        cancel_v["services"]["server"]["note"],
        "cancelled pending start"
    );

    let slow_res = slow_start_child.wait_with_output().unwrap();
    assert_eq!(
        slow_res.status.code(),
        Some(5),
        "cancelled `slow-start` should exit 5 START_CANCELLED: stdout={} stderr={}",
        String::from_utf8_lossy(&slow_res.stdout),
        String::from_utf8_lossy(&slow_res.stderr)
    );
    let slow_v: Value = serde_json::from_slice(&slow_res.stdout).unwrap();
    assert_eq!(slow_v["ok"], false);
    assert_eq!(slow_v["error"]["code"], "START_CANCELLED");
    assert_eq!(slow_v["error"]["details"]["cancelled"], true);

    // Only `local` should remain active after cancelling `slow-start`.
    let after_cancel = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "status",
            "--active",
            "--compact",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(after_cancel.status.success());
    let after_v: Value = serde_json::from_slice(&after_cancel.stdout).unwrap();
    let active_deps = after_v["deployments"].as_array().unwrap();
    assert_eq!(
        active_deps.len(),
        1,
        "only `local` should remain active after cancelling `slow-start`: {after_v}"
    );
    assert_eq!(active_deps[0]["preset"], "local");

    // 2d. Clean up all deployments & daemon
    let stop_all = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "--all",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(stop_all.status.success());
    let daemon_stop = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "daemon",
            "stop",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(daemon_stop.status.success());
}

#[test]
fn e2e_v8_doctor_ok_parity_allow_missing_env_env_exclude_lints_and_post_verify() {
    // 1. `--help` top lines surface `runtree docs`
    let help_out = Command::new(runtree_bin()).arg("--help").output().unwrap();
    assert!(help_out.status.success());
    let help_head: String = String::from_utf8_lossy(&help_out.stdout)
        .lines()
        .take(5)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        help_head.contains("runtree docs"),
        "expected `runtree docs` discoverable at top of --help, got:\n{help_head}"
    );

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("v8repo");
    let state_dir = tmp.path().join("state");
    let _daemon_guard = DaemonGuard::for_state_dir(&state_dir);
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    fs::write(
        repo.join(".env"),
        "DATABASE_URL=postgresql://local/app\nPOSTGRES_PASSWORD=localpw\nSHARED_PUBLIC=hello\n",
    )
    .unwrap();

    fs::write(
        repo.join("api.py"),
        r#"import http.server, json, os, socketserver
port = int(os.environ['PORT'])
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header('content-type', 'application/json')
        self.end_headers()
        self.wfile.write(b'{"status":"ok"}')
    def do_POST(self):
        n = int(self.headers.get('content-length', '0'))
        raw = self.rfile.read(n).decode('utf-8') if n else ''
        data = json.loads(raw) if raw else {}
        out = json.dumps({"ok": True, "workspaceId": "ws-live-123", "echo": data.get("action")}).encode()
        self.send_response(200)
        self.send_header('content-type', 'application/json')
        self.end_headers()
        self.wfile.write(out)
    def log_message(self, *a): pass
socketserver.TCPServer.allow_reuse_address = True
with socketserver.TCPServer(('127.0.0.1', port), H) as httpd:
    httpd.serve_forever()
"#,
    )
    .unwrap();

    let proxy_port = free_port();
    let yaml = format!(
        r#"version: 1
project: v8e2e
routing:
  enabled: true
  tld: localhost
  port: {proxy_port}
services:
  api:
    environments:
      local:
        envFiles: [.env]
        command: "python3 api.py"
        route: true
        env:
          DATABASE_URL: "postgresql://127.0.0.1:5432/v8_{{{{ worktree.dbSlug }}}}"
        ready:
          http: "{{{{ internalUrl }}}}/health"
          json: {{ status: "ok" }}
          timeout: 15s
      staging:
        confirm: true
        envFiles: [.env, {{"path": ".env.staging", "required": true}}]
        command: "python3 api.py"
        route: true
        env:
          DATABASE_URL: "${{STAGING_DB_URL:?Set STAGING_DB_URL in .env.staging}}"
        ready:
          http: "{{{{ internalUrl }}}}/health"
          json: {{ status: "ok" }}
          timeout: 15s
  web:
    environments:
      local:
        envFiles: [.env]
        command: "python3 -c 'import time; time.sleep(60)'"
        envExclude:
          - DATABASE_URL
          - POSTGRES_*
      staging:
        confirm: true
        envFiles: [.env, {{"path": ".env.staging", "required": true}}]
        command: "python3 -c 'import time; time.sleep(60)'"
        envExclude:
          - DATABASE_URL
          - POSTGRES_*
tasks:
  bad-double-dollar:
    interpolate: false
    command: "echo '$${{SHOULD_WARN}}'"
verify:
  post-workspace:
    http: "{{{{ services.api.url }}}}/workspace"
    method: POST
    body:
      action: "check-{{{{ project }}}}"
    status: 200
    json:
      workspaceId: {{ "$exists": true, "$nonEmpty": true }}
      echo: {{ "$contains": "v8e2e", "$ne": "wrong" }}
presets:
  local:
    api: local
    web: local
  staging:
    api: staging
    web: staging
defaultPreset: local
"#
    );
    fs::write(repo.join("runtree.yaml"), yaml).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    // 2. `doctor -p staging --json` exits unsuccessfully and reports `"ok": false`.
    let doc_stg = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "doctor",
            "-p",
            "staging",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(!doc_stg.status.success());
    let doc_stg_v: Value = serde_json::from_slice(&doc_stg.stdout).unwrap();
    assert_eq!(
        doc_stg_v["ok"], false,
        "unhealthy doctor must emit ok:false: {doc_stg_v}"
    );
    assert_eq!(doc_stg_v["healthy"], false);

    // 3. `doctor --services --json` (default local) reports `configWarnings` for `$${` inside `interpolate: false`
    //    AND `services[].status == "ok"`
    let doc_local = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "doctor",
            "--services",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        doc_local.status.success(),
        "doctor local failed: {}",
        String::from_utf8_lossy(&doc_local.stdout)
    );
    let doc_local_v: Value = serde_json::from_slice(&doc_local.stdout).unwrap();
    assert_eq!(doc_local_v["ok"], true);
    assert_eq!(doc_local_v["healthy"], true);
    assert!(
        doc_local_v["checks"]["configWarnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("bad-double-dollar")),
        "expected configWarnings in doctor: {doc_local_v}"
    );
    assert_eq!(doc_local_v["checks"]["services"][0]["status"], "ok");

    // 4. `start -p staging --allow-missing-env` requires `--dry-run`.
    let bad_flag = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "-p",
            "staging",
            "--allow-missing-env",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert_eq!(bad_flag.status.code(), Some(2));

    // 5. `start -p staging --dry-run --allow-missing-env --compact --json` succeeds without `.env.staging`,
    //    reports missingRequiredEnvFiles/Vars, shadowing warning, `web` envExclude, and `--yes` in `nextActions`!
    let dry_stg = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "-p",
            "staging",
            "--dry-run",
            "--allow-missing-env",
            "--compact",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        dry_stg.status.success(),
        "staging dry-run --allow-missing-env failed: {}",
        String::from_utf8_lossy(&dry_stg.stdout)
    );
    let dry_stg_v: Value = serde_json::from_slice(&dry_stg.stdout).unwrap();
    assert_eq!(
        dry_stg_v["missingRequiredEnvFiles"],
        serde_json::json!([".env.staging"])
    );
    assert_eq!(
        dry_stg_v["missingRequiredEnvVars"],
        serde_json::json!(["STAGING_DB_URL"])
    );
    assert!(dry_stg_v.get("envWarnings").is_none());
    assert!(
        dry_stg_v["nextActions"][0]
            .as_str()
            .unwrap_or("")
            .contains("--yes"),
        "confirm:true dry-run nextActions should include --yes: {dry_stg_v}"
    );
    let full = cli_json(
        &repo,
        &state_dir,
        &["start", "-p", "staging", "--dry-run", "--allow-missing-env"],
        0,
    );
    let web_svc = &full["services"]["web"];
    assert!(web_svc["env"].is_object());
    assert!(
        web_svc["env"].get("DATABASE_URL").is_none(),
        "envExclude must strip DATABASE_URL from web: {web_svc}"
    );

    // 6. Live `start -p local --json`: executes `verify.post-workspace` (POST + JSON body + `$exists`/`$nonEmpty`/`$contains`/`$ne`).
    let start_ok = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "-p",
            "local",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        start_ok.status.success(),
        "v8 live start failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_ok.stdout),
        String::from_utf8_lossy(&start_ok.stderr)
    );
    let start_v: Value = serde_json::from_slice(&start_ok.stdout).unwrap();
    assert_eq!(start_v["verifyResults"][0]["id"], "post-workspace");
    assert_eq!(start_v["verifyResults"][0]["ok"], true);

    // 7. Clean shutdown
    let stop_all = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "--all",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(stop_all.status.success());
    let daemon_stop = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "daemon",
            "stop",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(daemon_stop.status.success());
}

#[test]
fn e2e_v9_daemon_flock_socket_watchdog_idle_exit_and_ready_probe_pacing() {
    use std::process::Stdio;

    let tmp = TempDir::new().unwrap();

    // 1. Single-instance `flock` + socket-inode liveness watchdog:
    //    Spawning a second daemon against the same `--state-dir` must exit cleanly without
    //    unlinking the winner's socket; unlinking `daemon.sock` must make the winner self-exit!
    let wd_state = tmp.path().join("wd-state");
    fs::create_dir_all(&wd_state).unwrap();
    let _wd_guard = DaemonGuard::for_state_dir(&wd_state);

    let d1 = ChildGuard::new(
        Command::new(runtree_bin())
            .args(["--state-dir", wd_state.to_str().unwrap(), "__daemon"])
            .env("RUNTREE_DAEMON_WATCHDOG_MS", "150")
            .env("RUNTREE_DAEMON_IDLE_TIMEOUT_SECS", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );

    // Wait for winner daemon to bind socket
    let mut running = false;
    for _ in 0..30 {
        let st = Command::new(runtree_bin())
            .args([
                "--state-dir",
                wd_state.to_str().unwrap(),
                "daemon",
                "status",
                "--json",
            ])
            .output()
            .unwrap();
        if let Ok(v) = serde_json::from_slice::<Value>(&st.stdout)
            && v["running"] == true
        {
            running = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(running, "expected primary daemon to start");

    // Second concurrent daemon on the same state dir must hit `flock` and exit 0 immediately!
    let dup_out = Command::new(runtree_bin())
        .args(["--state-dir", wd_state.to_str().unwrap(), "__daemon"])
        .output()
        .unwrap();
    assert!(
        dup_out.status.success(),
        "duplicate daemon should exit 0 under flock"
    );

    // Winner must STILL be alive and serving status!
    let st_after_dup = Command::new(runtree_bin())
        .args([
            "--state-dir",
            wd_state.to_str().unwrap(),
            "daemon",
            "status",
            "--json",
        ])
        .output()
        .unwrap();
    let st_v: Value = serde_json::from_slice(&st_after_dup.stdout).unwrap();
    assert_eq!(st_v["running"], true);
    assert_eq!(st_v["daemon"]["pid"], d1.id() as u64);

    // Unlink `daemon.sock` -> socket-inode watchdog must gracefully self-exit `d1` within ~1.5s!
    fs::remove_file(wd_state.join("daemon.sock")).unwrap();
    let mut d1_child = d1.take();
    let mut d1_exited = false;
    for _ in 0..30 {
        if let Ok(Some(_)) = d1_child.try_wait() {
            d1_exited = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    if !d1_exited {
        let _ = d1_child.kill();
        let _ = d1_child.wait();
    }
    assert!(
        d1_exited,
        "daemon must self-exit promptly when its socket file is unlinked!"
    );

    // 2. Idle auto-shutdown: daemon with `RUNTREE_DAEMON_IDLE_TIMEOUT_SECS=1` exits on its own!
    let idle_state = tmp.path().join("idle-state");
    fs::create_dir_all(&idle_state).unwrap();
    let _idle_guard = DaemonGuard::for_state_dir(&idle_state);

    let d_idle = ChildGuard::new(
        Command::new(runtree_bin())
            .args(["--state-dir", idle_state.to_str().unwrap(), "__daemon"])
            .env("RUNTREE_DAEMON_WATCHDOG_MS", "150")
            .env("RUNTREE_DAEMON_IDLE_TIMEOUT_SECS", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let mut d_idle_child = d_idle.take();
    let mut idle_exited = false;
    for _ in 0..40 {
        if let Ok(Some(_)) = d_idle_child.try_wait() {
            idle_exited = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    if !idle_exited {
        let _ = d_idle_child.kill();
        let _ = d_idle_child.wait();
    }
    assert!(
        idle_exited,
        "idle daemon should auto-exit cleanly after RUNTREE_DAEMON_IDLE_TIMEOUT_SECS=1"
    );

    // 3. `wait_for_service_ready` log-burst non-storm test:
    //    Emit 40 lines of boot output over 1.2s while `ready.command` has `interval: 400ms`.
    //    Previously, every single `PaneOutput` chunk cancelled sleep and fired `ready.command` (~40x)!
    //    Now `status_only` + pinned `sleep_until` keeps probe invocations strictly paced (<= 8).
    let repo = tmp.path().join("probe-pacing-repo");
    let state_dir = tmp.path().join("probe-state");
    fs::create_dir_all(&repo).unwrap();
    let _probe_guard = DaemonGuard::for_state_dir(&state_dir);

    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    let probe_count_file = tmp.path().join("probe_runs.log");
    let ready_marker = tmp.path().join("ready.ok");
    fs::write(
        repo.join("chatty.py"),
        format!(
            r#"
import pathlib, time
for i in range(40):
    print(f"BOOT_LOG_LINE_{{i}}", flush=True)
    time.sleep(0.03)
pathlib.Path({:?}).write_text("ok")
time.sleep(30)
"#,
            ready_marker.to_string_lossy()
        ),
    )
    .unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: pacertest
routing:
  enabled: false
services:
  chatty:
    environments:
      local:
        command: "python3 chatty.py"
        ready:
          command: "echo tick >> '{}' && test -f '{}'"
          interval: 400ms
          timeout: 15s
presets:
  local:
    chatty: local
defaultPreset: local
"#,
            probe_count_file.display(),
            ready_marker.display()
        ),
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    let start_t0 = std::time::Instant::now();
    let start_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "-p",
            "local",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    let start_elapsed = start_t0.elapsed();
    assert!(
        start_out.status.success(),
        "chatty start failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_out.stdout),
        String::from_utf8_lossy(&start_out.stderr)
    );

    let probe_ticks = fs::read_to_string(&probe_count_file)
        .unwrap_or_default()
        .lines()
        .count();
    let max_expected_ticks = (start_elapsed.as_millis() / 400) as usize + 5;
    assert!(
        probe_ticks <= max_expected_ticks && probe_ticks < 25,
        "ready.command fired {probe_ticks} times during {}ms log burst (expected <= {max_expected_ticks} and < 25 with 400ms interval — PaneOutput storm regression!)",
        start_elapsed.as_millis()
    );

    let stop_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "--all",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(stop_out.status.success());
}

#[test]
fn external_worktree_lazy_auto_hydration_wt_setup_and_wt_local_init_doctor() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state_dir = tmp.path().join("state");
    fs::create_dir_all(repo.join("backend")).unwrap();
    let _guard = DaemonGuard::for_state_dir(&state_dir);

    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    fs::write(
        repo.join(".gitignore"),
        ".env\nbackend/.env\nhydrated.marker\n",
    )
    .unwrap();
    fs::write(repo.join("backend/keep.txt"), "ok\n").unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: hydapp
routing:
  enabled: false
worktree:
  copy:
    - .env
    - backend/.env
tasks:
  seed:
    command: "echo PIN=$COREPACK_ENABLE_AUTO_PIN MAIN=$RUNTREE_MAIN_PATH SLUG={{ worktree.slug }} > hydrated.marker"
services:
  app:
    environments:
      local:
        prepare: [seed]
        envFiles: [.env, backend/.env]
        command: "sh -c 'echo HYD_BOOT MAIN_VAL=$MAIN_FLAG BACKEND=$BACKEND_FLAG && sleep 30'"
presets:
  local:
    app: local
defaultPreset: local
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    // Gitignored env files exist ONLY in `main`
    fs::write(repo.join(".env"), "MAIN_FLAG=hydrated_ok_42\n").unwrap();
    fs::write(repo.join("backend/.env"), "BACKEND_FLAG=ready_7\n").unwrap();

    // 1. Create an external linked worktree via plain `git worktree add` (NOT `runtree wt new`)
    let ext_wt = tmp.path().join("feat-external");
    run_git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "feat/external",
            ext_wt.to_str().unwrap(),
        ],
    );
    assert!(!ext_wt.join(".env").exists());
    assert!(!ext_wt.join("backend/.env").exists());

    // 2. `start --dry-run --json` previews hydration without mutating disk
    let dry_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--dry-run",
            "--json",
        ])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(dry_out.status.success());
    let dry_json: Value = serde_json::from_slice(&dry_out.stdout).unwrap();
    assert_eq!(dry_json["worktreeSetup"]["status"], "dry-run");
    assert_eq!(dry_json["worktreeSetup"]["hydrated"], false);
    assert_eq!(
        dry_json["worktreeSetup"]["wouldCopy"],
        serde_json::json!([".env", "backend/.env"])
    );
    assert!(!ext_wt.join(".env").exists(), "dry-run must not copy files");

    // 3. First `runtree start` auto-hydrates BEFORE resolving `.env` files!
    let start_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--json",
        ])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(
        start_out.status.success(),
        "lazy start failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_out.stdout),
        String::from_utf8_lossy(&start_out.stderr)
    );
    let start_json: Value = serde_json::from_slice(&start_out.stdout).unwrap();
    assert_eq!(start_json["worktreeSetup"]["status"], "hydrated");
    assert_eq!(
        start_json["worktreeSetup"]["copied"],
        serde_json::json!([".env", "backend/.env"])
    );

    // An ordinary shell hook gets no package manager defaults.
    let marker = fs::read_to_string(ext_wt.join("hydrated.marker")).unwrap();
    assert!(
        marker.contains(&format!(
            "PIN={} ",
            std::env::var("COREPACK_ENABLE_AUTO_PIN").unwrap_or_default()
        )) && marker.contains("SLUG=feat-external"),
        "unexpected task marker: {marker}"
    );
    // Verify out-of-tree stamp leaves zero untracked stamp files in `git status`
    let git_status = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&git_status.stdout)
            .trim()
            .is_empty(),
        "worktree hydration must not leave untracked repo files: {}",
        String::from_utf8_lossy(&git_status.stdout)
    );

    // Verify service received env vars from the freshly copied `.env` & `backend/.env`!
    std::thread::sleep(std::time::Duration::from_millis(250));
    let logs_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "logs",
            "app",
            "--plain",
        ])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(logs_out.status.success());
    let logs_txt = String::from_utf8_lossy(&logs_out.stdout);
    assert!(
        logs_txt.contains("HYD_BOOT MAIN_VAL=hydrated_ok_42 BACKEND=ready_7"),
        "service should see lazily copied .env values: {logs_txt}"
    );

    // Existing destinations are preserved.
    let setup_hit = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "wt",
            "setup",
            "--json",
        ])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(setup_hit.status.success());
    let setup_hit_json: Value = serde_json::from_slice(&setup_hit.stdout).unwrap();
    assert_eq!(setup_hit_json["status"], "already-hydrated");

    // 5. Local edit to `.env` is preserved unless `--force` is passed
    fs::write(ext_wt.join(".env"), "MAIN_FLAG=local_override\n").unwrap();
    let skip_copy = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "wt",
            "setup",
            "--only",
            "copy",
            "--json",
        ])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(skip_copy.status.success());
    let skip_json: Value = serde_json::from_slice(&skip_copy.stdout).unwrap();
    assert!(
        skip_json["skippedExisting"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == ".env"),
        "existing .env should be skipped without --force: {skip_json}"
    );
    assert_eq!(
        fs::read_to_string(ext_wt.join(".env")).unwrap(),
        "MAIN_FLAG=local_override\n"
    );

    let force_copy = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "wt",
            "setup",
            "--only",
            "copy",
            "--force",
            "--json",
        ])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(force_copy.status.success());
    assert_eq!(
        fs::read_to_string(ext_wt.join(".env")).unwrap(),
        "MAIN_FLAG=hydrated_ok_42\n"
    );

    // 6. Worktree-local `init --agents-only` and `doctor` write & check inside `ext_wt` (NOT `main`!)
    let init_wt = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "init",
            "--agents-only",
            "--force",
            "--yes",
            "--json",
        ])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(init_wt.status.success());
    assert!(
        ext_wt.join(".agents/skills/runtree/SKILL.md").is_file(),
        "init --agents-only must write SKILL.md inside the active linked worktree"
    );
    assert!(
        !repo.join(".agents/skills/runtree/SKILL.md").exists(),
        "init --agents-only inside a linked worktree must NOT dirty main!"
    );

    let doc_wt = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "doctor",
            "--json",
        ])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(doc_wt.status.success());
    let doc_json: Value = serde_json::from_slice(&doc_wt.stdout).unwrap();
    assert_eq!(doc_json["checks"]["agentSkill"]["exists"], true);
    assert_eq!(doc_json["checks"]["agentSkill"]["inSync"], true);
    assert!(
        doc_json["checks"]["agentSkill"]["path"]
            .as_str()
            .unwrap()
            .contains("feat-external"),
        "doctor agentSkill.path must resolve to current worktree: {doc_json}"
    );

    // 7. Stop cleanly
    let stop_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "--all",
            "--json",
        ])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(stop_out.status.success());
}

#[test]
fn external_worktree_deletion_cleaned_by_wt_gc_with_safe_post_remove() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state_dir = tmp.path().join("state");
    let post_remove_log = tmp.path().join("post_remove.log");
    fs::create_dir_all(&repo).unwrap();
    let _guard = DaemonGuard::for_state_dir(&state_dir);

    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: gctest
routing:
  enabled: false
worktree:
  postRemove:
    - "echo POST_REMOVE:{{{{ worktree.slug }}}}:{{{{ worktree.dbSlug }}}}:{{{{ worktree.slot }}}} >> '{}'"
services:
  worker:
    environments:
      local:
        command: "sh -c 'echo WORKER_RUNNING && sleep 30'"
presets:
  local:
    worker: local
defaultPreset: local
"#,
            post_remove_log.display()
        ),
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    let vanish_wt = tmp.path().join("feat-vanish");
    run_git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "feat/vanish",
            vanish_wt.to_str().unwrap(),
        ],
    );

    // Start service in `feat-vanish`
    let start_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--json",
        ])
        .current_dir(&vanish_wt)
        .output()
        .unwrap();
    assert!(start_out.status.success());

    // Simulate external harness deleting the worktree directory directly
    fs::remove_dir_all(&vanish_wt).unwrap();

    // 1. `wt gc --dry-run --json` detects the vanished worktree and its orphan panes
    let gc_dry = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "wt",
            "gc",
            "--dry-run",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(gc_dry.status.success());
    let gc_dry_json: Value = serde_json::from_slice(&gc_dry.stdout).unwrap();
    assert_eq!(gc_dry_json["dryRun"], true);
    assert_eq!(gc_dry_json["cleanedCount"], 1);
    assert_eq!(gc_dry_json["orphans"][0]["slug"], "feat-vanish");
    assert!(gc_dry_json["orphans"][0]["orphanPanes"].as_u64().unwrap() >= 1);

    // 2. Live `wt gc --prune-git --json` stops orphan panes, runs `postRemove`, frees slot, prunes git
    let gc_run = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "wt",
            "gc",
            "--prune-git",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        gc_run.status.success(),
        "wt gc failed: stdout={} stderr={}",
        String::from_utf8_lossy(&gc_run.stdout),
        String::from_utf8_lossy(&gc_run.stderr)
    );
    let gc_json: Value = serde_json::from_slice(&gc_run.stdout).unwrap();
    assert_eq!(gc_json["cleanedCount"], 1);
    assert_eq!(gc_json["gitPruned"], true);
    assert!(gc_json["orphans"][0]["stoppedPanes"].as_u64().unwrap() >= 1);

    let log_txt = fs::read_to_string(&post_remove_log).unwrap();
    assert!(
        log_txt.contains("POST_REMOVE:feat-vanish:feat_vanish:1"),
        "expected postRemove hook with deleted worktree's slug/dbSlug/slot, got: {log_txt}"
    );

    // 3. Verify daemon has 0 panes left
    let d_status = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "daemon",
            "status",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(d_status.status.success());
    let d_json: Value = serde_json::from_slice(&d_status.stdout).unwrap();
    assert_eq!(d_json["daemon"]["paneCount"], 0);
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
    let doc_out = Command::new(runtree_bin())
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
    let dry1 = Command::new(runtree_bin())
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
    let open_out = Command::new(runtree_bin())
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
    let dry2 = Command::new(runtree_bin())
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
    let before = Command::new(runtree_bin())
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
    let after = Command::new(runtree_bin())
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

    let prompt_cmd = Command::new(runtree_bin())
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
    let doc = Command::new(runtree_bin())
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
    let setup = Command::new(runtree_bin())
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
    let setup_again = Command::new(runtree_bin())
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
    let setup_force = Command::new(runtree_bin())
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
fn restart_enforces_confirmation_on_protected_environment() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state_dir = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: confirm-restart
routing:
  enabled: false
services:
  web:
    environments:
      staging:
        confirm: true
        command: "echo ok"
presets:
  staging:
    web: staging
defaultPreset: staging
"#,
    )
    .unwrap();

    let out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "restart",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(4),
        "expected exit code 4 (CONFIRMATION_REQUIRED), got {:?}: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout)
    );
    let body: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(body["error"]["code"], "CONFIRMATION_REQUIRED");
}

#[test]
fn end_to_end_legacy_https_monorepo_zero_source_change() {
    use std::net::TcpStream;

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("condens-fixture");
    let wt_b = tmp.path().join("condens-wt-b");
    let state_dir = tmp.path().join("state");
    let runtree_home = tmp.path().join("home_runtree");
    let _daemon_guard = DaemonGuard::for_state_dir(&state_dir);

    // 1. Build a legacy HTTPS monorepo (no root package.json; independent webapp/, functions/, backend/, shared_stuff_orig/)
    for rel in [
        "webapp",
        "functions",
        "backend",
        "shared_stuff_orig",
        "scripts",
        "local_certificates",
    ] {
        fs::create_dir_all(repo.join(rel)).unwrap();
    }
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    // Self-signed TLS cert/key for `localhost` (simulates existing trusted local dev certs)
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    fs::write(
        repo.join("local_certificates/localhost.pem"),
        cert.cert.pem(),
    )
    .unwrap();
    fs::write(
        repo.join("local_certificates/localhost-key.pem"),
        cert.key_pair.serialize_pem(),
    )
    .unwrap();

    // Manifests (no root package.json!)
    fs::write(
        repo.join("webapp/package.json"),
        r#"{"name":"webapp","scripts":{"dev":"python3 server.py"}}"#,
    )
    .unwrap();
    fs::write(
        repo.join("functions/package.json"),
        r#"{"name":"functions","scripts":{"start":"python3 server.py"}}"#,
    )
    .unwrap();
    fs::write(
        repo.join("backend/package.json"),
        r#"{"name":"backend","scripts":{"start":"python3 server.py"}}"#,
    )
    .unwrap();
    fs::write(
        repo.join("shared_stuff_orig/package.json"),
        r#"{"name":"shared-lib","scripts":{"test":"echo ok"}}"#,
    )
    .unwrap();
    fs::write(repo.join("shared_stuff_orig/version.txt"), "synced-v1\n").unwrap();

    // Base `.env.base` containing JSON-encoded regional URLs to test `envJsonPatch`
    fs::write(
        repo.join("functions/.env.base"),
        "CONDENS_BACKEND_SERVER_URLS={\"eu\":\"https://backend-staging.condens.io\",\"us\":\"https://backend-staging-us.condens.io\"}\n",
    )
    .unwrap();
    fs::write(
        repo.join("scripts/sync_shared.sh"),
        "#!/bin/sh\nmkdir -p backend/shared_copy\ncp shared_stuff_orig/version.txt backend/shared_copy/version.txt\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            repo.join("scripts/sync_shared.sh"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }

    // Backend HTTPS + WebSocket server (checks external tunnel TCP connectivity on /health, supports WSS upgrade on /ws)
    let tunnel_port = free_port();
    fs::write(
        repo.join("backend/server.py"),
        r#"import base64, hashlib, json, os, socket, ssl, threading
port = int(os.environ['PORT'])
tunnel_port = int(os.environ['TUNNEL_PORT'])
cert_file = os.environ['CERT_FILE']
key_file = os.environ['KEY_FILE']
wt_slug = os.environ.get('RUNTREE_WORKTREE_SLUG', 'unknown')

ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(certfile=cert_file, keyfile=key_file)

def handle(conn):
    try:
        data = conn.recv(4096).decode('utf-8', 'ignore')
        if not data:
            return
        lines = data.split('\r\n')
        req_line = lines[0]
        path = req_line.split(' ')[1] if len(req_line.split(' ')) > 1 else '/'
        headers = {}
        for l in lines[1:]:
            if ':' in l:
                k, v = l.split(':', 1)
                headers[k.strip().lower()] = v.strip()
        if headers.get('upgrade', '').lower() == 'websocket' and 'sec-websocket-key' in headers:
            key = headers['sec-websocket-key'] + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11'
            accept = base64.b64encode(hashlib.sha1(key.encode()).digest()).decode()
            resp = (
                "HTTP/1.1 101 Switching Protocols\r\n"
                "Upgrade: websocket\r\n"
                "Connection: Upgrade\r\n"
                f"Sec-WebSocket-Accept: {accept}\r\n"
                f"X-Runtree-Worktree: {wt_slug}\r\n\r\n"
            )
            conn.sendall(resp.encode())
            return
        if path == '/health':
            # Verify shared external tunnel is reachable
            with socket.create_connection(('127.0.0.1', tunnel_port), timeout=1.0):
                pass
            synced = open('shared_copy/version.txt').read().strip()
            body = f"backend server is healthy slug={wt_slug} synced={synced}".encode()
            conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: " + str(len(body)).encode() + b"\r\n\r\n" + body)
        else:
            body = json.dumps({"service": "backend", "slug": wt_slug, "port": port}).encode()
            conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: " + str(len(body)).encode() + b"\r\n\r\n" + body)
    except Exception as e:
        msg = str(e).encode()
        try:
            conn.sendall(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: " + str(len(msg)).encode() + b"\r\n\r\n" + msg)
        except Exception:
            pass
    finally:
        try:
            conn.close()
        except Exception:
            pass

srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
srv.bind(('127.0.0.1', port))
srv.listen(32)
while True:
    raw, _ = srv.accept()
    try:
        tls_conn = ctx.wrap_socket(raw, server_side=True)
        threading.Thread(target=handle, args=(tls_conn,), daemon=True).start()
    except Exception:
        try:
            raw.close()
        except Exception:
            pass
"#,
    )
    .unwrap();

    // Functions HTTPS server returning injected origins + patched JSON map
    fs::write(
        repo.join("functions/server.py"),
        r#"import http.server, json, os, socketserver, ssl
port = int(os.environ['PORT'])
cert_file = os.environ['CERT_FILE']
key_file = os.environ['KEY_FILE']

class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == '/health':
            body = b"functions server is healthy"
            self.send_response(200)
            self.send_header('Content-Type', 'text/plain')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        else:
            payload = {
                "appUrl": os.environ.get("CONDENS_APP_URL"),
                "backendUrls": json.loads(os.environ.get("CONDENS_BACKEND_SERVER_URLS", "{}")),
                "functionsUrls": json.loads(os.environ.get("CONDENS_FUNCTIONS_SERVER_URLS", "{}")),
                "wsOrigin": os.environ.get("BACKEND_WS_ORIGIN"),
                "hasProxyCa": "NODE_EXTRA_CA_CERTS" in os.environ,
            }
            out = json.dumps(payload).encode()
            self.send_response(200)
            self.send_header('Content-Type', 'application/json')
            self.send_header('Content-Length', str(len(out)))
            self.end_headers()
            self.wfile.write(out)
    def log_message(self, *a): pass

socketserver.TCPServer.allow_reuse_address = True
httpd = socketserver.TCPServer(('127.0.0.1', port), H)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(certfile=cert_file, keyfile=key_file)
httpd.socket = ctx.wrap_socket(httpd.socket, server_side=True)
httpd.serve_forever()
"#,
    )
    .unwrap();

    // Webapp HTTPS server serving `/app` and `/src/main.app.js`
    fs::write(
        repo.join("webapp/server.py"),
        r#"import http.server, os, socketserver, ssl
port = int(os.environ['PORT'])
cert_file = os.environ['CERT_FILE']
key_file = os.environ['KEY_FILE']
slug = os.environ.get('RUNTREE_WORKTREE_SLUG', 'unknown')

class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == '/app':
            body = f"<html><script src='/src/main.app.js'></script><body>wt={slug} port={port}</body></html>".encode()
            ct = 'text/html'
        elif self.path == '/src/main.app.js':
            body = f"export const backend = {os.environ.get('VUE_APP_BACKEND_SERVER_URLS', '{}')};\n".encode()
            ct = 'application/javascript'
        else:
            body = b"ok"
            ct = 'text/plain'
        self.send_response(200)
        self.send_header('Content-Type', ct)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a): pass

socketserver.TCPServer.allow_reuse_address = True
httpd = socketserver.TCPServer(('127.0.0.1', port), H)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(certfile=cert_file, keyfile=key_file)
httpd.socket = ctx.wrap_socket(httpd.socket, server_side=True)
httpd.serve_forever()
"#,
    )
    .unwrap();

    fs::write(repo.join(".gitignore"), "backend/shared_copy/\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "initial legacy https monorepo"]);

    // Create second git worktree `wt-b` BEFORE adding runtree.yaml (and copy runtree.yaml to wt-b or commit? Keep runtree.yaml untracked in main to verify strict single-file `git status --short`!)
    // Actually commit runtree.yaml on main so wt-b shares the exact same tracked repo config while verifying ZERO other files changed!
    let cert_abs = repo.join("local_certificates/localhost.pem");
    let key_abs = repo.join("local_certificates/localhost-key.pem");
    let runtree_yaml = format!(
        r#"version: 1
project: condens
notes:
  - "Direct HTTPS monorepo with shared external DB tunnel."
routing:
  mode: direct
  https: true
  host: localhost
prerequisites:
  tls-cert:
    file: "local_certificates/localhost.pem"
    hint: "Install local TLS certificate"
  local-dns:
    host: "localhost"
    expectLoopback: true
  python-runtime:
    command: "python3 --version"
  tunnel-cli:
    command: "definitely-missing-tunnel-cli-xyz --version"
    skipIfReused: tunnel
    hint: "Start your SSH tunnel or install tunnel CLI"
tasks:
  sync:
    command: "./scripts/sync_shared.sh"
services:
  tunnel:
    environments:
      staging:
        scope: repository
        command: "python3 -c 'import time; time.sleep(60)'"
        reuseExternal:
          port: {tunnel_port}
          matchCwd: false
        ready:
          tcp: "127.0.0.1:{tunnel_port}"
        env:
          KEY_FILE: "{key_file}"
          CERT_FILE: "{cert_file}"
          TUNNEL_PORT: "{tunnel_port}"
  backend:
    environments:
      staging:
        dir: backend
        command: "python3 server.py"
        dependsOn: [tunnel]
        beforeStart: [sync]
        route:
          portVar: PORT
        ready:
          http: "{{{{ origin }}}}/health"
          bodyContains: "backend server is healthy"
          timeout: 15s
        env:
          KEY_FILE: "{key_file}"
          CERT_FILE: "{cert_file}"
          TUNNEL_PORT: "{tunnel_port}"
  functions:
    environments:
      staging:
        dir: functions
        command: "python3 server.py"
        dependsOn: [backend]
        envFiles: [.env.base]
        route:
          portVar: PORT
        env:
          KEY_FILE: "{key_file}"
          CERT_FILE: "{cert_file}"
          TUNNEL_PORT: "{tunnel_port}"
          CONDENS_APP_URL: "{{{{ services.webapp.url }}}}"
          BACKEND_WS_ORIGIN: "{{{{ services.backend.wsOrigin }}}}"
        envJson:
          CONDENS_FUNCTIONS_SERVER_URLS:
            eu: "{{{{ origin }}}}"
            us: "https://functions-staging-us.condens.io"
        envJsonPatch:
          CONDENS_BACKEND_SERVER_URLS:
            eu: "{{{{ services.backend.origin }}}}"
        ready:
          http: "{{{{ origin }}}}/health"
          bodyContains: "functions server is healthy"
          timeout: 15s
  webapp:
    environments:
      staging:
        dir: webapp
        command: "python3 server.py"
        dependsOn: [functions]
        route:
          path: /app
        envJson:
          VUE_APP_BACKEND_SERVER_URLS:
            eu: "{{{{ services.backend.origin }}}}"
            us: "https://backend-staging-us.condens.io"
        ready:
          http: "{{{{ url }}}}"
          bodyContains: "/src/main.app.js"
          timeout: 15s
        env:
          KEY_FILE: "{key_file}"
          CERT_FILE: "{cert_file}"
          TUNNEL_PORT: "{tunnel_port}"
verify:
  webapp-entry:
    http: "{{{{ services.webapp.origin }}}}/src/main.app.js"
    bodyContains: "https://localhost:"
  functions-config:
    http: "{{{{ services.functions.origin }}}}/info"
    json:
      hasProxyCa: false
      backendUrls.us: "https://backend-staging-us.condens.io"
presets:
  staging:
    tunnel: staging
    backend: staging
    functions: staging
    webapp: staging
defaultPreset: staging
"#,
        cert_file = cert_abs.display(),
        key_file = key_abs.display()
    );
    fs::write(repo.join("runtree.yaml"), &runtree_yaml).unwrap();

    // 2. Verify strict single-file repo footprint BEFORE committing runtree.yaml: ONLY `?? runtree.yaml`!
    let git_st = Command::new("git")
        .args(["status", "--short"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&git_st.stdout).trim(),
        "?? runtree.yaml",
        "only runtree.yaml may be added — zero source, manifest, .gitignore, or agent-doc modifications!"
    );

    // Commit ONLY runtree.yaml so linked worktree `wt-b` sees it cleanly without touching any app files
    run_git(&repo, &["add", "runtree.yaml"]);
    run_git(&repo, &["commit", "-m", "add runtree.yaml"]);
    run_git(
        &repo,
        &["worktree", "add", "-b", "feat-b", wt_b.to_str().unwrap()],
    );

    let personal = personal_file(&repo, &state_dir);
    fs::write(
        &personal,
        "configMode: merge\nopen:\n  schemes: { https: \"none\" }\n",
    )
    .unwrap();

    // 4. Before starting external tunnel, `doctor --services --json` must FAIL `tunnel-cli` prerequisite with custom hint!
    let doc_fail = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "doctor",
            "--services",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(
        !doc_fail.status.success(),
        "expected doctor to fail missing prereq before external tunnel starts"
    );
    let doc_fail_v: Value = serde_json::from_slice(&doc_fail.stdout).unwrap();
    assert_eq!(doc_fail_v["ok"], false);
    assert!(
        doc_fail_v["checks"]["config"]["sources"]["personal"]["path"]
            .as_str()
            .unwrap_or("")
            .ends_with(personal.to_str().unwrap()),
        "expected out-of-tree project override path in doctor: {doc_fail_v}"
    );
    let prereqs_fail = doc_fail_v["checks"]["prerequisites"].as_array().unwrap();
    let tunnel_cli_chk = prereqs_fail
        .iter()
        .find(|p| p["id"] == "tunnel-cli")
        .unwrap();
    assert_eq!(tunnel_cli_chk["ok"], false);
    assert_eq!(
        tunnel_cli_chk["hint"],
        "Start your SSH tunnel or install tunnel CLI"
    );

    // 5. Start external shared TCP tunnel process OUTSIDE runtree
    let tunnel_proc = Command::new("python3")
        .args([
            "-c",
            &format!(
                "import socket, time\ns = socket.socket()\ns.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)\ns.bind(('127.0.0.1', {tunnel_port}))\ns.listen(16)\nwhile True:\n    c, _ = s.accept()\n    c.close()\n"
            ),
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let _tunnel_guard = ChildGuard(Some(tunnel_proc));
    for _ in 0..40 {
        if TcpStream::connect(("127.0.0.1", tunnel_port)).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(TcpStream::connect(("127.0.0.1", tunnel_port)).is_ok());

    // Now `doctor --services --json` MUST pass because `tunnel-cli` has `skipIfReused: tunnel` and external tunnel is detected!
    let doc_ok = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "doctor",
            "--services",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(
        doc_ok.status.success(),
        "doctor should pass once external tunnel is running: {}",
        String::from_utf8_lossy(&doc_ok.stdout)
    );
    let doc_ok_v: Value = serde_json::from_slice(&doc_ok.stdout).unwrap();
    assert_eq!(doc_ok_v["ok"], true);
    let prereqs_ok = doc_ok_v["checks"]["prerequisites"].as_array().unwrap();
    let tunnel_cli_ok = prereqs_ok.iter().find(|p| p["id"] == "tunnel-cli").unwrap();
    assert_eq!(tunnel_cli_ok["status"], "skipped");
    assert_eq!(tunnel_cli_ok["ok"], true);

    // 6. Start BOTH worktrees (`main` and `wt-b`) simultaneously!
    let start_a = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(
        start_a.status.success(),
        "start main failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_a.stdout),
        String::from_utf8_lossy(&start_a.stderr)
    );
    let start_a_v: Value = serde_json::from_slice(&start_a.stdout).unwrap();

    let start_b = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--json",
        ])
        .current_dir(&wt_b)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(
        start_b.status.success(),
        "start wt-b failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_b.stdout),
        String::from_utf8_lossy(&start_b.stderr)
    );
    let start_b_v: Value = serde_json::from_slice(&start_b.stdout).unwrap();

    // Extract allocated ports & URLs from start results: all 6 app ports must be distinct, tunnel reused externally
    let get_svc = |v: &Value, id: &str| v["services"][id].clone();
    let tunnel_a = get_svc(&start_a_v, "tunnel");
    let tunnel_b = get_svc(&start_b_v, "tunnel");
    assert_eq!(tunnel_a["action"], "reused");
    assert_eq!(tunnel_a["origin"], "external");
    assert_eq!(tunnel_b["action"], "reused");
    assert_eq!(tunnel_b["origin"], "external");

    let backend_a_port = get_svc(&start_a_v, "backend")["port"].as_u64().unwrap();
    let functions_a_port = get_svc(&start_a_v, "functions")["port"].as_u64().unwrap();
    let webapp_a_port = get_svc(&start_a_v, "webapp")["port"].as_u64().unwrap();
    let backend_b_port = get_svc(&start_b_v, "backend")["port"].as_u64().unwrap();
    let functions_b_port = get_svc(&start_b_v, "functions")["port"].as_u64().unwrap();
    let webapp_b_port = get_svc(&start_b_v, "webapp")["port"].as_u64().unwrap();

    let all_ports: std::collections::HashSet<u64> = [
        backend_a_port,
        functions_a_port,
        webapp_a_port,
        backend_b_port,
        functions_b_port,
        webapp_b_port,
    ]
    .into_iter()
    .collect();
    assert_eq!(
        all_ports.len(),
        6,
        "all 6 worktree service ports must be distinct"
    );

    let webapp_a_url = get_svc(&start_a_v, "webapp")["url"]
        .as_str()
        .unwrap()
        .to_string();
    let webapp_b_url = get_svc(&start_b_v, "webapp")["url"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        webapp_a_url,
        format!("https://localhost:{webapp_a_port}/app")
    );
    assert_eq!(
        webapp_b_url,
        format!("https://localhost:{webapp_b_port}/app")
    );

    // 7. Verify `runtree url webapp` (bare stdout in pipe!), `runtree url --json`, `open --list --json`,
    //    `status -w current --compact --json`, `status --active --compact --json`, and `prompt operate --json`!
    let bare_url = Command::new(runtree_bin())
        .args(["--state-dir", state_dir.to_str().unwrap(), "url", "webapp"])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(bare_url.status.success());
    assert_eq!(
        String::from_utf8_lossy(&bare_url.stdout).trim(),
        webapp_a_url
    );

    let open_list = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "open",
            "--list",
            "--json",
        ])
        .current_dir(&wt_b)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(open_list.status.success());
    let open_list_txt = String::from_utf8_lossy(&open_list.stdout);
    assert!(
        open_list_txt.contains(&webapp_b_url),
        "open --list={open_list_txt}"
    );
    assert!(
        !open_list_txt.contains("<allocated-port>"),
        "must never leak placeholder: {open_list_txt}"
    );

    let status_compact = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "status",
            "-w",
            "current",
            "--compact",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(status_compact.status.success());
    let status_v: Value = serde_json::from_slice(&status_compact.stdout).unwrap();
    assert_eq!(
        status_v["deployments"][0]["services"]["webapp"]["port"],
        webapp_a_port
    );
    assert_eq!(
        status_v["deployments"][0]["services"]["webapp"]["url"],
        webapp_a_url
    );
    assert_eq!(
        status_v["deployments"][0]["services"]["tunnel"]["state"],
        "external"
    );
    assert!(
        status_v["deployments"][0]["services"]["webapp"]
            .get("panes")
            .is_none(),
        "compact status must omit pane blobs"
    );

    let status_active = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "status",
            "--active",
            "--compact",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(status_active.status.success());
    let active_v: Value = serde_json::from_slice(&status_active.stdout).unwrap();
    assert_eq!(active_v["deployments"].as_array().unwrap().len(), 2);

    // Verify `runtree verify --json` passes on both worktrees
    for dir_cur in [&repo, &wt_b] {
        let ver = Command::new(runtree_bin())
            .args([
                "--state-dir",
                state_dir.to_str().unwrap(),
                "verify",
                "--json",
            ])
            .current_dir(dir_cur)
            .env("RUNTREE_HOME", &runtree_home)
            .output()
            .unwrap();
        assert!(
            ver.status.success(),
            "verify failed in {}: {}",
            dir_cur.display(),
            String::from_utf8_lossy(&ver.stdout)
        );
    }

    // Verify direct `wss://` WebSocket handshake succeeds on BOTH worktrees' backends!
    for (port, expected_slug) in [(backend_a_port, "main"), (backend_b_port, "feat-b")] {
        let ws_check = Command::new("python3")
            .args([
                "-c",
                &format!(
                    "import socket, ssl\nctx = ssl._create_unverified_context()\ns = ctx.wrap_socket(socket.create_connection(('127.0.0.1', {port}), timeout=3), server_hostname='localhost')\ns.sendall(b'GET /ws HTTP/1.1\\r\\nHost: localhost:{port}\\r\\nUpgrade: websocket\\r\\nConnection: Upgrade\\r\\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\\r\\nSec-WebSocket-Version: 13\\r\\n\\r\\n')\nresp = s.recv(1024).decode()\nassert '101 Switching Protocols' in resp, resp\nassert 'X-Runtree-Worktree: {expected_slug}' in resp, resp\nprint('WSS_OK')\n"
                ),
            ])
            .output()
            .unwrap();
        assert!(
            ws_check.status.success(),
            "WSS handshake failed for {expected_slug}: {}",
            String::from_utf8_lossy(&ws_check.stderr)
        );
    }

    // Verify `prompt operate --json` works without any repository SKILL.md
    let op_out = Command::new(runtree_bin())
        .args(["prompt", "operate", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(op_out.status.success());
    let op_v: Value = serde_json::from_slice(&op_out.stdout).unwrap();
    assert!(
        op_v["prompt"]
            .as_str()
            .unwrap()
            .contains("Direct HTTPS monorepo with shared external DB tunnel.")
    );

    // 8. Repeated `start` is idempotent, and `restart` cleanly propagates live ports across services/URLs/verify
    let start_idem = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(start_idem.status.success());
    let idem_v: Value = serde_json::from_slice(&start_idem.stdout).unwrap();
    assert_eq!(get_svc(&idem_v, "webapp")["port"], webapp_a_port);

    let restart_a = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "restart",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(
        restart_a.status.success(),
        "restart main failed: {}",
        String::from_utf8_lossy(&restart_a.stdout)
    );
    let restart_v: Value = serde_json::from_slice(&restart_a.stdout).unwrap();
    let restarted_webapp_url = get_svc(&restart_v, "webapp")["url"]
        .as_str()
        .unwrap()
        .to_string();
    let url_after_restart = Command::new(runtree_bin())
        .args(["--state-dir", state_dir.to_str().unwrap(), "url", "webapp"])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(url_after_restart.status.success());
    assert_eq!(
        String::from_utf8_lossy(&url_after_restart.stdout).trim(),
        restarted_webapp_url
    );

    // 9. Stopping `wt-b` preserves `main` AND preserves external `tunnel`, and makes `open`/`url` on `wt-b` fail fast with `SERVICE_NOT_RUNNING` (exit 3)!
    let stop_b = Command::new(runtree_bin())
        .args(["--state-dir", state_dir.to_str().unwrap(), "stop", "--json"])
        .current_dir(&wt_b)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(stop_b.status.success());
    let stop_b_v: Value = serde_json::from_slice(&stop_b.stdout).unwrap();
    let stop_tunnel = &stop_b_v["services"]["tunnel"];
    assert_eq!(stop_tunnel["action"], "kept-external");
    assert!(
        TcpStream::connect(("127.0.0.1", tunnel_port)).is_ok(),
        "external tunnel must survive stop"
    );

    // `main` still passes verify after `wt-b` stopped!
    let ver_a_after = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "verify",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(ver_a_after.status.success());

    // Stopped `wt-b`: `open webapp` and `url webapp` fail fast with SERVICE_NOT_RUNNING (exit 3)
    let open_stopped = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "open",
            "webapp",
            "--json",
        ])
        .current_dir(&wt_b)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert_eq!(open_stopped.status.code(), Some(3));
    let open_stopped_v: Value = serde_json::from_slice(&open_stopped.stdout).unwrap();
    assert_eq!(open_stopped_v["error"]["code"], "SERVICE_NOT_RUNNING");

    let url_stopped = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "url",
            "webapp",
            "--json",
        ])
        .current_dir(&wt_b)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert_eq!(url_stopped.status.code(), Some(3));
    let url_stopped_v: Value = serde_json::from_slice(&url_stopped.stdout).unwrap();
    assert_eq!(url_stopped_v["error"]["code"], "SERVICE_NOT_RUNNING");

    // 10. Verify ZERO unexpected repository modifications occurred during all operations
    let git_st_end = Command::new("git")
        .args(["status", "--short"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&git_st_end.stdout).trim(),
        "",
        "repo working tree must remain completely clean after full lifecycle!"
    );

    // Clean stop of remaining deployment
    let stop_all = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "--all",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(stop_all.status.success());
}

#[test]
fn e2e_cow_clone_disk_and_stale_gc() {
    let tmp = TempDir::new().unwrap();
    let runtree_home = tmp.path().join("runtree-home");
    let repo = tmp.path().join("cow-repo");
    fs::create_dir_all(repo.join("backend/node_modules/pkg")).unwrap();

    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    fs::write(
        repo.join(".gitignore"),
        "backend/node_modules/\nbackend/.install_ran\npre_remove_log.txt\n",
    )
    .unwrap();
    fs::write(
        repo.join("backend/package-lock.json"),
        r#"{"lockfileVersion":3,"packages":{"pkg":{"version":"1.0.0"}}}"#,
    )
    .unwrap();
    fs::write(
        repo.join("backend/node_modules/pkg/index.js"),
        "module.exports = 42;\n".repeat(256),
    )
    .unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"version: 1
project: cowdemo
services:
  web:
    environments:
      local:
        command: sleep 5
presets:
  local:
    web: local
defaultPreset: local
worktree:
  clone:
    - backend/node_modules
  preRemove:
    - "echo {{ worktree.slug }} >> {{ worktree.mainPath }}/pre_remove_log.txt"
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "initial"]);

    // Seed a clean linked checkout when CoW is available.
    let wt_base = tmp.path().join("wts");
    let new_clean = Command::new(runtree_bin())
        .args([
            "wt",
            "new",
            "feat-clean",
            "--base-dir",
            wt_base.to_str().unwrap(),
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(
        new_clean.status.success(),
        "wt new feat-clean failed: {}\n{}",
        String::from_utf8_lossy(&new_clean.stdout),
        String::from_utf8_lossy(&new_clean.stderr)
    );
    let clean_v: Value = serde_json::from_slice(&new_clean.stdout).unwrap();
    let wt_clean_path = PathBuf::from(clean_v["worktree"]["path"].as_str().unwrap());
    let cloned_list = clean_v["cloned"].as_array().unwrap();
    if !cloned_list.is_empty() {
        assert_eq!(cloned_list[0], "backend/node_modules");
        assert!(
            wt_clean_path
                .join("backend/node_modules/pkg/index.js")
                .is_file()
        );
    }

    // 2. Create dirty linked worktree (must be protected by `wt gc --stale`)
    let new_dirty = Command::new(runtree_bin())
        .args([
            "wt",
            "new",
            "feat-dirty",
            "--base-dir",
            wt_base.to_str().unwrap(),
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(new_dirty.status.success());
    let dirty_v: Value = serde_json::from_slice(&new_dirty.stdout).unwrap();
    let wt_dirty_path = PathBuf::from(dirty_v["worktree"]["path"].as_str().unwrap());
    fs::write(wt_dirty_path.join("uncommitted.txt"), "wip").unwrap();

    // 3. `wt list --disk --json` reports per-worktree apparent & allocated bytes + hydration timestamp
    let list_disk = Command::new(runtree_bin())
        .args(["wt", "list", "--disk", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(list_disk.status.success());
    let list_v: Value = serde_json::from_slice(&list_disk.stdout).unwrap();
    assert!(
        list_v["diskBySlug"]["feat-clean"]["apparentBytes"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert!(
        list_v["diskBySlug"]["feat-clean"]
            .get("lastHydratedAt")
            .is_none()
    );
    assert!(list_v["totalApparentBytes"].as_u64().unwrap() > 0);

    // 4. `wt gc --stale 0s --dry-run --json` selects feat-clean and protects feat-dirty
    let gc_dry = Command::new(runtree_bin())
        .args(["wt", "gc", "--stale", "0s", "--dry-run", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(gc_dry.status.success());
    let dry_v: Value = serde_json::from_slice(&gc_dry.stdout).unwrap();
    assert!(
        dry_v["staleCandidates"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["slug"] == "feat-clean"),
        "expected feat-clean candidate: {dry_v}"
    );
    assert!(
        dry_v["staleSkipped"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["slug"] == "feat-dirty" && s["reason"] == "dirty-working-tree"),
        "expected feat-dirty protected: {dry_v}"
    );
    assert!(wt_clean_path.is_dir(), "dry-run must not remove feat-clean");

    // 5. Real `wt gc --stale 0s --json` removes feat-clean (running preRemove) and preserves feat-dirty
    let gc_live = Command::new(runtree_bin())
        .args(["wt", "gc", "--stale", "0s", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(
        gc_live.status.success(),
        "wt gc --stale failed: {}",
        String::from_utf8_lossy(&gc_live.stdout)
    );
    let live_v: Value = serde_json::from_slice(&gc_live.stdout).unwrap();
    assert!(
        live_v["staleRemoved"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["slug"] == "feat-clean"),
        "expected feat-clean removed: {live_v}"
    );
    assert!(live_v["reclaimedApparentBytes"].as_u64().unwrap() > 0);
    assert!(
        !wt_clean_path.exists(),
        "feat-clean directory must be removed"
    );
    assert!(
        wt_dirty_path.is_dir(),
        "dirty worktree must survive stale GC"
    );
    let pre_log = fs::read_to_string(repo.join("pre_remove_log.txt")).unwrap();
    assert!(
        pre_log.contains("feat-clean"),
        "preRemove hook must run on stale removal"
    );
}

#[test]
fn e2e_roadmap_health_recovery_env_command_and_share_cookies() {
    use std::io::{Read, Write};
    use std::net::TcpStream;

    let tmp = TempDir::new().unwrap();
    let state_dir = tmp.path().join("state");
    let runtree_home = tmp.path().join("runtree-home");
    let repo = tmp.path().join("rm-repo");
    fs::create_dir_all(&repo).unwrap();
    let _guard = DaemonGuard::for_state_dir(&state_dir);

    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    let proxy_port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };

    // Counter + mutable secret file backing `envCommand:` to prove RAM cache + `--refresh-env`
    let fetch_count_file = tmp.path().join("env_fetch_count.txt");
    let secret_src_file = tmp.path().join("secret_val.txt");
    let health_marker = tmp.path().join("health_ok.flag");
    fs::write(&fetch_count_file, "0").unwrap();
    fs::write(&secret_src_file, "secret-v1-token").unwrap();

    fs::write(
        repo.join("server.py"),
        format!(
            r#"import http.server, json, os, pathlib, socketserver, sys
port = int(os.environ["PORT"])
marker = pathlib.Path({:?})
marker.write_text(str(os.getpid()))

class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args): pass
    def do_GET(self):
        if self.path == "/health":
            if marker.exists():
                self.send_response(200)
                self.end_headers()
                self.wfile.write(b"ok")
            else:
                self.send_response(503)
                self.end_headers()
                self.wfile.write(b"db pool dead")
        elif self.path == "/login":
            self.send_response(200)
            self.send_header("Set-Cookie", "sid=abc123; Path=/; HttpOnly")
            self.send_header("Set-Cookie", "sub=1; Domain=web.rmdemo.localhost; Path=/")
            self.send_header("Set-Cookie", "__Host-csrf=sec; Path=/; Secure")
            self.end_headers()
            self.wfile.write(b"logged-in")
        else:
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(json.dumps({{
                "secret": os.environ.get("API_SECRET", ""),
                "regions": json.loads(os.environ.get("REGIONAL_URLS", "{{}}")),
            }}).encode())

class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

Server(("127.0.0.1", port), Handler).serve_forever()
"#,
            health_marker.to_string_lossy()
        ),
    )
    .unwrap();

    let env_cmd_script = format!(
        r#"import json, pathlib
cf = pathlib.Path({:?})
n = int(cf.read_text().strip()) + 1
cf.write_text(str(n))
sec = pathlib.Path({:?}).read_text().strip()
print(json.dumps({{
    "API_SECRET": sec,
    "FETCH_SEQ": n,
    "REGIONAL_URLS": {{"eu": "https://old-eu.example", "us": "https://us.example"}}
}}))"#,
        fetch_count_file.to_string_lossy(),
        secret_src_file.to_string_lossy()
    );

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"version: 1
project: rmdemo
routing:
  port: {proxy_port}
  shareCookies: true
services:
  web:
    environments:
      local:
        envCommand:
          shell: python3 -c
          format: json
          ttl: 10m
          timeout: 10s
          command: |
            {}
        command: python3 server.py
        route: true
        envJsonPatch:
          REGIONAL_URLS:
            eu: "{{{{ origin }}}}"
        ready:
          http: "{{{{ internalUrl }}}}/health"
          timeout: 15s
        health:
          http: "{{{{ internalUrl }}}}/health"
          interval: 1s
          timeout: 1s
          failures: 2
          action: restart
        restart: never
        maxRestarts: 3
presets:
  local:
    web: local
defaultPreset: local
"#,
            env_cmd_script.replace('\n', "\n            ")
        ),
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "initial"]);

    // 1. `doctor --json` surfaces non-failing `cookieScope` advisory
    let doc = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "doctor",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(doc.status.success());
    let doc_v: Value = serde_json::from_slice(&doc.stdout).unwrap();
    assert_eq!(doc_v["healthy"], true);
    let cookie_note = doc_v["checks"]["cookieScope"].as_str().unwrap();
    assert!(cookie_note.contains("routing.shareCookies is enabled"));
    assert!(cookie_note.contains("rmdemo.localhost"));

    // 2. `start --json` evaluates `envCommand` ONCE and caches it strictly in daemon RAM
    let start_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(
        start_out.status.success(),
        "start failed: {}\n{}",
        String::from_utf8_lossy(&start_out.stdout),
        String::from_utf8_lossy(&start_out.stderr)
    );
    assert_eq!(fs::read_to_string(&fetch_count_file).unwrap().trim(), "1");

    // `runtree env web --reveal --json` hits daemon RAM cache (count stays 1!) and confirms envJsonPatch
    let env_cached = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "env",
            "web",
            "--reveal",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(env_cached.status.success());
    let env_v: Value = serde_json::from_slice(&env_cached.stdout).unwrap();
    assert_eq!(env_v["variables"]["API_SECRET"], "secret-v1-token");
    assert_eq!(
        fs::read_to_string(&fetch_count_file).unwrap().trim(),
        "1",
        "daemon RAM cache must serve envCommand without re-executing"
    );
    let reg_urls: Value =
        serde_json::from_str(env_v["variables"]["REGIONAL_URLS"].as_str().unwrap()).unwrap();
    assert_eq!(reg_urls["us"], "https://us.example");
    let started: Value = serde_json::from_slice(&start_out.stdout).unwrap();
    let id = started["id"].as_str().unwrap();
    assert_eq!(
        reg_urls["eu"],
        format!("http://{id}.rmdemo.localhost:{proxy_port}")
    );

    // Redacted `runtree env web --json` scrubs API_SECRET
    let env_redacted = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "env",
            "web",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    let red_v: Value = serde_json::from_slice(&env_redacted.stdout).unwrap();
    assert_ne!(red_v["variables"]["API_SECRET"], "secret-v1-token");

    // Mutate secret source and pass `--refresh-env` -> busts daemon RAM cache (count becomes 2!)
    fs::write(&secret_src_file, "secret-v2-rotated").unwrap();
    let env_refreshed = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "env",
            "web",
            "--reveal",
            "--refresh-env",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(env_refreshed.status.success());
    let ref_v: Value = serde_json::from_slice(&env_refreshed.stdout).unwrap();
    assert_eq!(ref_v["variables"]["API_SECRET"], "secret-v2-rotated");
    assert_eq!(fs::read_to_string(&fetch_count_file).unwrap().trim(), "2");

    // Verify ZERO secret cache files were written to state_dir on disk
    for entry in fs::read_dir(&state_dir).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().to_string();
        assert!(
            matches!(name.as_str(), "daemon.sock" | "daemon.lock" | "daemon.json"),
            "unexpected file written to state_dir (secrets must stay RAM-only): {name}"
        );
    }

    // 3. Live proxy HTTP request verifies `routing.shareCookies: true` rewrites Set-Cookie headers
    let mut stream = TcpStream::connect(("127.0.0.1", proxy_port)).unwrap();
    stream
        .write_all(
            format!(
                "GET /login HTTP/1.1\r\nHost: {id}.rmdemo.localhost:{proxy_port}\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        )
        .unwrap();
    let mut raw_resp = String::new();
    stream.read_to_string(&mut raw_resp).unwrap();
    assert!(
        raw_resp.contains("sid=abc123; Path=/; HttpOnly; Domain=rmdemo.localhost"),
        "expected rewritten host-only Set-Cookie:\n{raw_resp}"
    );
    assert!(
        raw_resp.contains("sub=1; Domain=rmdemo.localhost; Path=/"),
        "expected rewritten subdomain Set-Cookie:\n{raw_resp}"
    );
    assert!(
        raw_resp.contains("__Host-csrf=sec; Path=/; Secure\r\n"),
        "expected __Host- cookie left untouched:\n{raw_resp}"
    );

    // 4. Continuous `health:` monitoring: Healthy -> remove marker -> action: restart -> recovers Healthy!
    let mut pid1: Option<u64> = None;
    for _ in 0..30 {
        let st = Command::new(runtree_bin())
            .args([
                "--state-dir",
                state_dir.to_str().unwrap(),
                "status",
                "-w",
                "current",
                "--compact",
                "--json",
            ])
            .current_dir(&repo)
            .env("RUNTREE_HOME", &runtree_home)
            .output()
            .unwrap();
        let v: Value = serde_json::from_slice(&st.stdout).unwrap();
        if v["deployments"][0]["services"]["web"]["health"] == "healthy" {
            pid1 = v["deployments"][0]["services"]["web"]["pid"].as_u64();
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let pid1 = pid1.expect("expected web to reach health=healthy");

    // Break /health (503) -> after 2 failures (~2s), daemon restarts web (even under restart: never!)
    fs::remove_file(&health_marker).unwrap();
    let mut recovered = false;
    let mut last_web = Value::Null;
    for _ in 0..60 {
        let st = Command::new(runtree_bin())
            .args([
                "--state-dir",
                state_dir.to_str().unwrap(),
                "status",
                "-w",
                "current",
                "--compact",
                "--json",
            ])
            .current_dir(&repo)
            .env("RUNTREE_HOME", &runtree_home)
            .output()
            .unwrap();
        let v: Value = serde_json::from_slice(&st.stdout).unwrap();
        let web = &v["deployments"][0]["services"]["web"];
        last_web = web.clone();
        if web["restartCount"].as_u64().unwrap_or(0) >= 1
            && web["pid"].as_u64() != Some(pid1)
            && web["health"] == "healthy"
        {
            recovered = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    if !recovered {
        let logs = Command::new(runtree_bin())
            .args([
                "--state-dir",
                state_dir.to_str().unwrap(),
                "logs",
                "web",
                "--plain",
            ])
            .current_dir(&repo)
            .env("RUNTREE_HOME", &runtree_home)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        panic!(
            "expected continuous health monitor to auto-restart web and recover Healthy (pid1={pid1}, marker_exists={}, last_web={last_web}, logs={logs})",
            health_marker.exists()
        );
    }

    // Clean shutdown
    let stop_all = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "--all",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(stop_all.status.success());
}

#[test]
fn e2e_exec_adhoc_service_and_deployment_commands() {
    let tmp = TempDir::new().unwrap();
    let state_dir = tmp.path().join("state");
    let runtree_home = tmp.path().join("runtree-home");
    let repo = tmp.path().join("exec-repo");
    fs::create_dir_all(repo.join("apps/api")).unwrap();
    let _guard = DaemonGuard::for_state_dir(&state_dir);

    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    let proxy_port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };

    fs::write(
        repo.join("apps/api/server.py"),
        r#"import http.server, os, socketserver
port = int(os.environ["PORT"])
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"ok")
class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True
Server(("127.0.0.1", port), H).serve_forever()
"#,
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"version: 1
project: execapp
routing:
  port: {proxy_port}
services:
  api:
    environments:
      local:
        envCommand:
          format: json
          ttl: 10m
          command: 'printf ''{{"API_SECRET":"top-secret-exec","REGIONS":{{"eu":"old","us":"https://us.example"}}}}'''
        dir: apps/api
        command: python3 server.py
        route: true
        envExclude: [BLOCKED_VAR]
        env:
          ROOT_ENV_VAR: "root_hello"
          ENV_SCOPE_VAR: "local-only"
          SERVICE_TAG: "api-svc"
          PORT: "3100"
          HOST: "configured-host"
        envJsonPatch:
          REGIONS:
            eu: "{{{{ origin }}}}"
        ready:
          http: "{{{{ internalUrl }}}}/"
          timeout: 15s
      staging:
        envCommand:
          format: json
          ttl: 10m
          command: 'printf ''{{"API_SECRET":"top-secret-exec","REGIONS":{{"eu":"old","us":"https://us.example"}}}}'''
        confirm: true
        dir: apps/api
        command: python3 server.py
        route: true
        envExclude: [BLOCKED_VAR]
        env:
          ROOT_ENV_VAR: "root_hello"
          SERVICE_TAG: "api-svc"
          PORT: "3100"
          HOST: "configured-host"
        envJsonPatch:
          REGIONS:
            eu: "{{{{ origin }}}}"
        ready:
          http: "{{{{ internalUrl }}}}/"
          timeout: 15s
presets:
  local:
    api: local
  staging:
    api: staging
defaultPreset: local
"#
        ),
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "initial"]);

    // Start `api` so live route port is allocated and `envCommand` is warm in daemon RAM cache
    let start = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(
        start.status.success(),
        "start failed: {}",
        String::from_utf8_lossy(&start.stdout)
    );
    let start_v: Value = serde_json::from_slice(&start.stdout).unwrap();
    let live_port = start_v["services"]["api"]["port"].as_u64().unwrap();
    let vars = cli_json(&repo, &state_dir, &["env", "api"], 0);
    assert_eq!(vars["variables"]["PORT"], live_port.to_string());
    assert_eq!(vars["variables"]["HOST"], "127.0.0.1");

    // 1. Passthrough mode (`-s api`, no `--json`): streams raw stdout (even when piped!), runs in `apps/api`,
    //    injects live RUNTREE_PORT_API, envCommand, envJsonPatch, --set override, and strips host+env `envExclude`.
    let pass_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "exec",
            "-s",
            "api",
            "--set",
            "CLI_OVERRIDE=yes123",
            "--",
            "python3",
            "-c",
            r#"import json, os; print(json.dumps({
                "cwd": os.path.basename(os.getcwd()),
                "port": os.environ.get("RUNTREE_PORT_API"),
                "secret": os.environ.get("API_SECRET"),
                "regions": json.loads(os.environ.get("REGIONS", "{}")),
                "cli": os.environ.get("CLI_OVERRIDE"),
                "blocked": os.environ.get("BLOCKED_VAR"),
                "tag": os.environ.get("SERVICE_TAG"),
            }))"#,
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .env("BLOCKED_VAR", "from-host-shell")
        .output()
        .unwrap();
    assert!(
        pass_out.status.success(),
        "exec passthrough failed: {}",
        String::from_utf8_lossy(&pass_out.stderr)
    );
    let pass_v: Value = serde_json::from_slice(&pass_out.stdout).unwrap();
    assert_eq!(pass_v["cwd"], "api");
    assert_eq!(pass_v["port"], live_port.to_string());
    assert_eq!(pass_v["secret"], "top-secret-exec");
    assert_eq!(pass_v["regions"]["us"], "https://us.example");
    assert_eq!(
        pass_v["regions"]["eu"],
        format!(
            "http://{}.execapp.localhost:{proxy_port}",
            start_v["id"].as_str().unwrap()
        )
    );
    assert_eq!(pass_v["cli"], "yes123");
    assert!(
        pass_v["blocked"].is_null(),
        "envExclude must strip both inherited & host BLOCKED_VAR"
    );
    assert_eq!(pass_v["tag"], "api-svc");

    // 2. Passthrough preserves exact non-zero child exit code (42) with zero spurious wrapper output
    let exit_42 = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "x",
            "-s",
            "api",
            "--",
            "python3",
            "-c",
            "import sys; print('raw-line'); sys.exit(42)",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert_eq!(exit_42.status.code(), Some(42));
    assert_eq!(String::from_utf8_lossy(&exit_42.stdout).trim(), "raw-line");

    // 3. `--shell 'sh -c'` expands resolved env vars & pipes; omitted `-s` runs in worktree root with deployment env
    let root_shell = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "exec",
            "--shell",
            "sh -c",
            "--",
            "printf '%s|%s|%s' \"$(basename \"$PWD\")\" \"$ENV_SCOPE_VAR\" \"$RUNTREE_PORT_API\"",
        ])
        .current_dir(repo.join("apps/api"))
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(root_shell.status.success());
    assert_eq!(
        String::from_utf8_lossy(&root_shell.stdout),
        format!("exec-repo||{live_port}")
    );

    // 4. Explicit `--json` captures & scrubs stdout/stderr separately, and returns exit 7 EXEC_FAILED on failure
    let json_ok = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "exec",
            "--json",
            "-s",
            "api",
            "--shell",
            "sh -c",
            "--",
            "echo \"DATABASE_URL=postgres://u:$API_SECRET@127.0.0.1:5432/db\"; echo 'err-note' >&2",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(json_ok.status.success());
    let json_ok_v: Value = serde_json::from_slice(&json_ok.stdout).unwrap();
    assert_eq!(json_ok_v["ok"], true);
    assert_eq!(json_ok_v["service"], "api");
    assert_eq!(json_ok_v["exitCode"], 0);
    assert!(
        json_ok_v["stdout"]
            .as_str()
            .unwrap()
            .contains("***REDACTED***")
    );
    assert_eq!(json_ok_v["stderr"], "err-note");

    let json_fail = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "exec",
            "--json",
            "-s",
            "api",
            "--shell",
            "sh -c",
            "--",
            "echo 'bad-stderr' >&2; exit 5",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert_eq!(json_fail.status.code(), Some(7));
    let json_fail_v: Value = serde_json::from_slice(&json_fail.stdout).unwrap();
    assert_eq!(json_fail_v["ok"], false);
    assert_eq!(json_fail_v["error"]["code"], "EXEC_FAILED");
    assert_eq!(json_fail_v["error"]["details"]["processExitCode"], 5);
    assert_eq!(json_fail_v["error"]["details"]["stderr"], "bad-stderr");

    // 5. Protected staging env enforces `confirm: true` (exit 4) unless `--yes` or `--dry-run` is passed
    let stg_blocked = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "exec",
            "-p",
            "staging",
            "-s",
            "api",
            "--",
            "echo",
            "nope",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert_eq!(stg_blocked.status.code(), Some(4));

    let stg_dry = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "exec",
            "-p",
            "staging",
            "-s",
            "api",
            "--dry-run",
            "--json",
            "--",
            "echo",
            "preview",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(stg_dry.status.success());
    let dry_v: Value = serde_json::from_slice(&stg_dry.stdout).unwrap();
    assert_eq!(dry_v["dryRun"], true);
    assert_eq!(dry_v["confirmRequired"], true);
    assert_ne!(dry_v["variables"]["API_SECRET"], "top-secret-exec");

    let stg_yes = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "exec",
            "-p",
            "staging",
            "-s",
            "api",
            "--yes",
            "--",
            "echo",
            "confirmed",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(stg_yes.status.success());
    assert_eq!(String::from_utf8_lossy(&stg_yes.stdout).trim(), "confirmed");

    // 6. `--timeout` kills slow child process group and returns EXEC_TIMEOUT (exit 6)
    let to_out = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "exec",
            "-s",
            "api",
            "--timeout",
            "200ms",
            "--",
            "sleep",
            "10",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert_eq!(to_out.status.code(), Some(6));
    let to_v: Value = serde_json::from_slice(&to_out.stdout).unwrap();
    assert_eq!(to_v["error"]["code"], "EXEC_TIMEOUT");

    // Clean shutdown
    let stop_all = Command::new(runtree_bin())
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "--all",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(stop_all.status.success());
}

#[test]
fn explain_reports_declared_reuse_and_task_sites_passively() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    fs::write(
        root.join("runtree.yaml"),
        r#"
version: 1
project: sample
services:
  app:
    environments:
      dev:
        command: arbitrary
        envCommand: touch secret-command
        dependsOn: [cache]
        beforeStart: [setup]
        prepare: [sync]
  cache:
    environments:
      local:
        command: arbitrary
        scope: repository
        reuseExternal: {port: 4356, process: private-canary}
tasks:
  setup: {command: command-canary, envFrom: cache, interval: 5m}
  sync: {command: touch synced, scope: worktree, watch: [src]}
"#,
    )
    .unwrap();
    let out = cli_json(root, &state, &["explain", "app=dev", "cache=local"], 0);
    let app = &out["services"]["app"];
    assert_eq!(
        app["requirements"]["cache"]["readsFrom"][0],
        "tasks.setup.envFrom"
    );
    assert_eq!(
        app["requirements"]["cache"]["waitsFor"][0],
        "services.app.environments.dev.dependsOn[0]"
    );
    assert_eq!(app["beforeStart"][0]["interval"], "5m");
    assert_eq!(app["prepare"][0]["scope"], "worktree");
    assert_eq!(out["services"]["cache"]["reuseExternalDeclared"], true);
    assert_eq!(out["services"]["cache"]["scope"], "repository");
    assert!(!out.to_string().contains("canary"));
    assert!(!root.join("secret-command").exists());
    assert!(!root.join("synced").exists());
    assert!(!state.join("daemon.sock").exists());
}

#[test]
fn incomplete_selections_explain_options_without_resolving_inputs() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    fs::write(
        root.join("runtree.yaml"),
        r#"
version: 1
project: choices
services:
  app:
    environments:
      dev:
        command: arbitrary
        envCommand: touch secret-command
        env: {API: "{{ services.api.origin }}"}
        compatibleWith: {api: [local, shared]}
  api:
    environments:
      remote: {url: https://example.test}
      shared: {url: https://other.test, compatibleWith: {mode: open}}
      local:
        command: arbitrary
        route: true
        dependsOn: [db]
        confirm: true
        compatibleWith: {mode: [open, limited]}
  mode:
    environments:
      open: {exports: {value: open}}
      limited: {exports: {value: limited}}
      closed: {exports: {value: closed}, compatibleWith: {app: dev}}
  db:
    environments:
      dev: {command: arbitrary}
"#,
    )
    .unwrap();
    for args in [
        &["explain", "app=dev", "mode=limited"][..],
        &["start", "mode=limited", "app=dev"],
        &["start", "--dry-run", "app=dev", "mode=limited"],
        &[
            "doctor",
            "--services",
            "--select",
            "app=dev",
            "--select",
            "mode=limited",
        ],
    ] {
        let out = cli_json(root, &state, args, 2);
        assert_eq!(out["error"]["code"], "INCOMPLETE_SELECTION");
        let m = &out["error"]["details"]["missing"]["api"];
        assert_eq!(m["compatible"], serde_json::json!(["local"]));
        assert_eq!(m["protected"][0], "local");
        assert_eq!(m["additionalRequirements"]["local"][0], "db");
        assert_eq!(m["incompatible"][0]["conflicts"][0]["service"], "app");
        assert_eq!(m["incompatible"][1]["conflicts"][0]["service"], "api");
        assert_eq!(
            m["reasons"]["app"]["readsFrom"][0],
            "services.app.environments.dev.env.API"
        );
        assert!(
            out["error"]["hint"]
                .as_str()
                .unwrap()
                .contains("start -i app=dev mode=limited")
        );
    }
    let explain = |mode: &str| cli_json(root, &state, &["explain", "app=dev", mode], 2);
    let blocked = explain("mode=closed");
    assert_eq!(
        blocked["error"]["details"]["missing"]["api"]["compatible"],
        serde_json::json!([])
    );
    assert!(
        blocked["error"]["message"]
            .as_str()
            .unwrap()
            .contains("No compatible")
    );
    assert_eq!(
        explain("mode=open")["error"]["details"]["missing"]["api"]["compatible"],
        serde_json::json!(["local", "shared"])
    );
    let mixed = cli_json(
        root,
        &state,
        &["explain", "app=dev", "mode=closed", "api=local"],
        2,
    );
    assert_eq!(mixed["error"]["details"]["conflicts"][0]["service"], "api");
    assert_eq!(
        mixed["error"]["details"]["missing"]["db"]["compatible"][0],
        "dev"
    );
    assert!(!root.join("secret-command").exists());
    assert!(!state.join("daemon.sock").exists());
}

#[test]
fn compatible_with_enforces_selection_rules_and_repairs_across_commands() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("compat-repo");
    let state = tmp.path().join("state");
    let _daemon = DaemonGuard::for_state_dir(&state);
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-q"]);
    run_git(&repo, &["config", "user.name", "Test"]);
    run_git(&repo, &["config", "user.email", "test@example.com"]);

    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: compat-cli
services:
  backend:
    environments:
      local:
        command: sleep 30
        dependsOn: [db]
      staging:
        url: https://backend-staging.example.test
        compatibleWith: { functions: [local, staging] }
      testing:
        url: https://backend-testing.example.test
        compatibleWith: { functions: [local, testing] }
  db:
    environments:
      staging:
        exports: { host: "127.0.0.1" }
        compatibleWith:
          backend: [local, staging]
          functions: [local, staging]
      testing:
        exports: { host: "127.0.0.1" }
        compatibleWith:
          backend: [local, testing]
          functions: [local, testing]
  functions:
    environments:
      local:
        command: sleep 30
        dependsOn: [db]
      staging: { url: https://fn-staging.example.test }
      testing: { url: https://fn-testing.example.test }
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "compat"]);

    let run = |args: &[&str], code| cli_json(&repo, &state, args, code);

    // 1. Incompatible combinations fail across explain, doctor, start --dry-run, and start
    for cmd in [
        &["explain", "backend=staging", "functions=testing"][..],
        &["start", "backend=staging", "functions=testing", "--dry-run"],
        &["start", "backend=staging", "functions=testing"],
        &[
            "start",
            "backend=local",
            "functions=staging",
            "db=testing",
            "--dry-run",
        ],
        &[
            "doctor",
            "--services",
            "--select",
            "backend=staging",
            "--select",
            "functions=testing",
        ],
    ] {
        let out = run(cmd, 2);
        assert_eq!(
            out["error"]["code"], "INCOMPATIBLE_SELECTION",
            "cmd={cmd:?}"
        );
        assert!(
            !out["error"]["details"]["conflicts"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert!(
            !out["error"]["details"]["suggestions"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }

    // 2. Valid selection succeeds in explain and start
    let plan = run(&["explain", "backend=staging", "functions=staging"], 0);
    assert_eq!(
        plan["services"]["backend"]["compatibleWith"]["functions"],
        serde_json::json!(["local", "staging"])
    );

    let started = run(
        &["start", "backend=staging", "functions=staging", "--compact"],
        0,
    );
    assert_eq!(started["id"], plan["id"]);

    // 3. Interactive `start -i` opened on an incompatible selection repairs it in a real PTY
    let pty_script = r#"
import fcntl, os, pty, select, struct, sys, termios, time
bin_path, state_dir, repo_dir = sys.argv[1], sys.argv[2], sys.argv[3]
pid, fd = pty.fork()
if pid == 0:
    os.chdir(repo_dir)
    os.environ.pop("RUNTREE_DAEMON_SOCKET", None)
    os.execv(bin_path, [
        bin_path, "--state-dir", state_dir, "start", "-i",
        "backend=staging", "functions=testing", "--dry-run", "--json"
    ])
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 100, 0, 0))
buf = b""
def drain(timeout=0.35):
    global buf
    end = time.time() + timeout
    while time.time() < end:
        r, _, _ = select.select([fd], [], [], 0.05)
        if r:
            try:
                chunk = os.read(fd, 4096)
                if not chunk:
                    break
                buf += chunk
            except OSError:
                break
drain(0.6)
# Open functions, move up from testing to staging, then preview.
for seq in [b"\x1b[B", b"\x1b[B", b"\r", b"\x1b[A", b"\r", b"\x1b[B", b"\r"]:
    os.write(fd, seq)
    drain(0.15)
drain(1.5)
_, status = os.waitpid(pid, 0)
os.close(fd)
sys.stdout.buffer.write(buf)
sys.exit(os.waitstatus_to_exitcode(status))
"#;
    let pty_out = Command::new("python3")
        .env("TERM", "xterm")
        .args([
            "-c",
            pty_script,
            runtree_bin(),
            state.to_str().unwrap(),
            repo.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        pty_out.status.success(),
        "PTY interactive repair failed: {}",
        String::from_utf8_lossy(&pty_out.stdout)
    );
    let pty_text = String::from_utf8_lossy(&pty_out.stdout).replace("\r\n", "\n");
    assert!(
        pty_text.contains("incompatible"),
        "expected Composer PTY output to show conflict indicator: {pty_text:?}"
    );
    let json_start = pty_text
        .rfind("{\n  \"confirmRequired\"")
        .or_else(|| pty_text.rfind("{\n  \""))
        .unwrap_or_else(|| panic!("no JSON object found in PTY output: {pty_text:?}"));
    let repaired: Value = serde_json::from_str(pty_text[json_start..].trim()).unwrap();
    assert_eq!(repaired["ok"], true);
    assert_eq!(repaired["id"], plan["id"]);
    assert_eq!(repaired["selections"]["backend"], "staging");
    assert_eq!(repaired["selections"]["functions"], "staging");

    // 4. Pressing Esc in `start -i` cancels cleanly with exit 0 and no JSON output
    let esc_script = r#"
import os, pty, select, sys, time
bin_path, state_dir, repo_dir = sys.argv[1], sys.argv[2], sys.argv[3]
pid, fd = pty.fork()
if pid == 0:
    os.chdir(repo_dir)
    os.environ.pop("RUNTREE_DAEMON_SOCKET", None)
    os.execv(bin_path, [
        bin_path, "--state-dir", state_dir, "start", "-i",
        "backend=staging", "functions=testing", "--dry-run", "--json"
    ])
buf = b""
end = time.time() + 0.5
while time.time() < end:
    r, _, _ = select.select([fd], [], [], 0.05)
    if r:
        try:
            chunk = os.read(fd, 4096)
            if not chunk: break
            buf += chunk
        except OSError:
            break
os.write(fd, b"\x1b")
end = time.time() + 1.0
while time.time() < end:
    r, _, _ = select.select([fd], [], [], 0.05)
    if r:
        try:
            chunk = os.read(fd, 4096)
            if not chunk: break
            buf += chunk
        except OSError:
            break
_, status = os.waitpid(pid, 0)
os.close(fd)
sys.stdout.buffer.write(buf)
sys.exit(os.waitstatus_to_exitcode(status))
"#;
    let esc_out = Command::new("python3")
        .env("TERM", "xterm")
        .args([
            "-c",
            esc_script,
            runtree_bin(),
            state.to_str().unwrap(),
            repo.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(esc_out.status.success());
    assert!(!String::from_utf8_lossy(&esc_out.stdout).contains("\"dryRun\""));

    run(&["stop", "--all"], 0);
}

#[test]
fn structured_exports_and_dry_run_validation_coverage_end_to_end() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("exports-coverage");
    let state = tmp.path().join("state");
    let _daemon = DaemonGuard::for_state_dir(&state);
    fs::create_dir_all(repo.join("web")).unwrap();
    run_git(&repo, &["init", "-q"]);
    run_git(&repo, &["config", "user.name", "Test"]);
    run_git(&repo, &["config", "user.email", "test@example.com"]);

    // Arbitrary executable name to ensure zero tool-specific behavior
    let runner = repo.join("web/emit-env");
    fs::write(
        &runner,
        "#!/bin/sh\nprintf '%s\\n%s\\n%s\\n' \"$APP_URLS\" \"$APP_CONFIG\" \"$EU_ONLY\" > \"$DUMP_PATH\"\nsleep 30\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&runner, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let dump_path = tmp.path().join("live-env.txt");
    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: expcov
services:
  backend:
    environments:
      local:
        command: sleep 30
        route: {{ mode: direct, host: localhost }}
        secrets: [API_SECRET]
        env:
          API_SECRET: "live-secret-do-not-leak"
        exports:
          urls:
            eu: "{{{{ origin }}}}"
            us: "https://us.example.test"
          auth:
            apiToken: "{{{{ env.API_SECRET }}}}"
  webapp:
    environments:
      local:
        dir: web
        command: ./emit-env
        envFiles:
          - path: .env.local
            required: true
        prerequisites:
          shell:
            command: "true"
            description: "Dummy prereq"
        env:
          DUMP_PATH: "{}"
          APP_URLS: "{{{{ services.backend.exports.urls }}}}"
          EU_ONLY: "{{{{ services.backend.exports.urls.eu }}}}"
          RENAMED_SECRET: "{{{{ services.backend.exports.auth.apiToken }}}}"
        envJson:
          APP_CONFIG:
            backends: "{{{{ services.backend.exports.urls }}}}"
        envJsonPatch:
          EXTRA_MAP:
            eu: "{{{{ services.backend.origin }}}}"
"#,
            dump_path.display()
        ),
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "fixture"]);

    let run = |args: &[&str], code| cli_json(&repo, &state, args, code);

    // 1. Partial dry-run with --allow-missing-env surfaces explicit validated/assumed/unverified coverage
    let partial = run(
        &[
            "start",
            "webapp=local",
            "backend=local",
            "--dry-run",
            "--allow-missing-env",
            "--compact",
        ],
        0,
    );
    assert_eq!(partial["validation"]["status"], "missing");
    let assumed = partial["validation"]["assumed"].as_array().unwrap();
    assert!(assumed.iter().any(|v| {
        v.as_str()
            .unwrap_or("")
            .contains("missing required envFiles")
    }));
    assert!(
        assumed
            .iter()
            .any(|v| v.as_str().unwrap_or("").contains("webapp:EXTRA_MAP"))
    );
    assert!(
        assumed
            .iter()
            .any(|v| v.as_str().unwrap_or("").contains("<backend-port>"))
    );
    let unverified = partial["validation"]["unverified"].as_array().unwrap();
    assert!(unverified.iter().any(|v| {
        v.as_str()
            .unwrap_or("")
            .contains("prerequisites (1 configured")
    }));
    assert!(!partial.to_string().contains("live-secret-do-not-leak"));

    // 2. Populate web/.env.local -> clean dry-run reports status=complete and real jsonPatches validated
    fs::write(
        repo.join("web/.env.local"),
        "EXTRA_MAP={\"us\":\"https://us-from-file.example.test\"}\n",
    )
    .unwrap();
    let dry_full = run(&["start", "webapp=local", "backend=local", "--dry-run"], 0);
    assert_eq!(dry_full["validation"]["status"], "complete");
    let validated = dry_full["validation"]["validated"].as_array().unwrap();
    assert!(validated.iter().any(|v| v == "envFiles"));
    assert!(validated.iter().any(|v| v == "jsonPatches"));
    assert_eq!(
        dry_full["services"]["webapp"]["env"]["RENAMED_SECRET"],
        runtree_protocol::REDACTED
    );
    assert!(!dry_full.to_string().contains("live-secret-do-not-leak"));

    // 3. Live start delivers exact structured JSON to the child process matching live allocated port
    let started = run(&["start", "webapp=local", "backend=local", "--compact"], 0);
    let live_port = started["services"]["backend"]["port"].as_u64().unwrap();
    let expected_origin = format!("http://localhost:{live_port}");
    for _ in 0..40 {
        if dump_path.is_file()
            && !fs::read_to_string(&dump_path)
                .unwrap_or_default()
                .is_empty()
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let dumped = fs::read_to_string(&dump_path).unwrap();
    let lines: Vec<&str> = dumped.lines().collect();
    assert_eq!(lines.len(), 3, "dumped={dumped:?}");
    let live_urls: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(live_urls["eu"], expected_origin);
    assert_eq!(live_urls["us"], "https://us.example.test");
    let live_cfg: Value = serde_json::from_str(lines[1]).unwrap();
    assert!(live_cfg["backends"].is_object());
    assert_eq!(live_cfg["backends"]["eu"], expected_origin);
    assert_eq!(lines[2], expected_origin);

    run(&["stop", "--all"], 0);
}

#[test]
fn targeted_verify_runs_only_the_requested_check_and_redacts_before_truncation() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: retry
services:
  app:
    environments:
      dev:
        command: sleep 40
        env: {API_TOKEN: private-marker-never-print-this-value}
        verify:
          inspect:
            command: |
              printf '%0220d%s' 0 "$API_TOKEN" >&2
              exit 9
verify:
  inspect: {command: touch unrelated}
"#,
    )
    .unwrap();
    let run = cli_json(repo, &state, &["start", "app=dev", "--no-verify"], 0);
    let retry = |name: &str, code| {
        cli_json(
            repo,
            &state,
            &[
                "verify",
                "--id",
                run["id"].as_str().unwrap(),
                "--check",
                name,
            ],
            code,
        )
    };
    assert_eq!(
        retry("missing", 3)["error"]["code"],
        "VERIFY_CHECK_NOT_FOUND"
    );
    let failed = retry("app.inspect", 6);
    assert!(!failed.to_string().contains("private-marker"));
    let checks = failed["error"]["details"]["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 1);
    assert_eq!(
        checks[0]["failure"]["field"],
        "services.app.environments.dev.verify.inspect.command"
    );
    assert_eq!(checks[0]["failure"]["processExitCode"], 9);
    assert!(!repo.join("unrelated").exists());
    assert_eq!(retry("inspect", 0)["passed"], 1);
    assert!(repo.join("unrelated").exists());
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
fn text_flag_and_compact_explain_work_in_pipes() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: explain-demo
routing: { mode: direct, host: 127.0.0.1 }
contexts:
  tier:
    staging: { values: { urls: { primary: "https://api-staging.example.test" } } }
    production: { confirm: true, values: { urls: { primary: "https://api-prod.example.test" } } }
services:
  db:
    environments:
      staging:
        scope: repository
        command: ./db-tunnel
        ports: { sql: 5431 }
        bind: { tier: staging }
        exports: { zone: primary }
      production:
        scope: repository
        command: ./db-tunnel-prod
        ports: { sql: 5432 }
        bind: { tier: production }
        exports: { zone: primary }
  api:
    environments:
      local:
        command: ./serve-api --port {{ port }}
        route: true
        dependsOn: [db]
        bind: { tier: null }
        exports:
          urls: "{{ contexts.tier.values.urls }}"
        exportsPatch:
          urls:
            "{{ services.db.exports.zone }}": "{{ origin }}"
  web:
    environments:
      local:
        command: ./serve-web --port {{ port }}
        route: true
        env:
          TIER: "{{ contexts.tier.name }}"
          API_URLS: "{{ services.api.exports.urls }}"
"#,
    )
    .unwrap();

    // 1. --text overrides non-TTY auto-JSON and prints concise grouped overview
    let text_out = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "--text",
            "explain",
            "web=local",
            "api=local",
            "db=production",
        ])
        .output()
        .unwrap();
    assert!(
        text_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&text_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&text_out.stdout);
    assert!(
        !stdout.trim_start().starts_with('{'),
        "expected text output, got JSON: {stdout}"
    );
    assert!(stdout.contains("Context tier: production (from db=production)"));
    assert!(stdout.contains("ports sql:5432"));
    assert!(stdout.contains("direct :auto"));
    assert!(stdout.contains("web reads context: tier"));
    assert!(stdout.contains("api exports urls (patched) → read by web"));
    assert!(stdout.contains("Requires confirmation: db=production (context:tier=production)"));
    // Non-verbose text omits exhaustive YAML field paths
    assert!(!stdout.contains("services.web.environments.local.env.API_URLS"));

    // 2. --text --verbose includes per-field requirement paths
    let verbose_out = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "--text",
            "explain",
            "--verbose",
            "web=local",
            "api=local",
            "db=staging",
        ])
        .output()
        .unwrap();
    assert!(verbose_out.status.success());
    let verbose_stdout = String::from_utf8_lossy(&verbose_out.stdout);
    assert!(verbose_stdout.contains("services.web.environments.local.env.API_URLS"));

    // 3. --compact emits single-line minified JSON without verbose requirement sites
    let compact_raw = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "explain",
            "--compact",
            "--json",
            "web=local",
            "api=local",
            "db=production",
        ])
        .output()
        .unwrap();
    assert!(compact_raw.status.success());
    let compact_text = String::from_utf8_lossy(&compact_raw.stdout);
    assert_eq!(compact_text.lines().count(), 1);
    let compact_json: Value = serde_json::from_str(compact_text.trim()).unwrap();
    assert_eq!(compact_json["ok"], true);
    assert_eq!(compact_json["compact"], true);
    assert_eq!(compact_json["confirmRequired"], true);
    assert_eq!(
        compact_json["protected"],
        serde_json::json!(["db=production"])
    );
    assert_eq!(
        compact_json["services"]["db"]["binds"]["tier"],
        "production"
    );
    assert_eq!(compact_json["services"]["db"]["protected"], true);
    assert_eq!(
        compact_json["services"]["web"]["readsContexts"],
        serde_json::json!(["tier"])
    );
    assert!(
        compact_json["services"]["web"]
            .get("requirements")
            .is_none()
    );
    assert!(compact_json["services"]["db"].get("waitsFor").is_none());

    // 4. --text conflicts with --json
    let conflict = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args(["--text", "--json", "explain", "web=local"])
        .output()
        .unwrap();
    assert!(!conflict.status.success());
}

#[test]
fn inspect_design_and_effective_config_report_structure_and_expand_anchors() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: inspect-cli
contexts:
  tier:
    staging: { values: { host: "staging.example.test" } }
    production: { values: { host: "prod.example.test" } }
services:
  api:
    environments:
      staging:
        url: "https://staging.example.test"
        bind: { tier: staging }
      production:
        url: "https://prod.example.test"
        bind: { tier: production }
        confirm: true
      base: &server_defaults
        dir: apps/api
        command: ./serve-api-base
        bind: { tier: null }
        secrets: [API_SECRET]
        env:
          LOG_LEVEL: info
          API_SECRET: super-secret-literal-12345
      local:
        <<: *server_defaults
        command: ./serve-api
  db:
    environments:
      staging:
        scope: repository
        command: ./tunnel-staging
        bind: { tier: staging }
      production:
        scope: repository
        command: ./tunnel-prod
        bind: { tier: production }
"#,
    )
    .unwrap();
    fs::write(
        personal_file(&repo,&state),
        "configMode: merge\nservices:\n  api:\n    environments:\n      local:\n        env:\n          LOCAL_OVERRIDE: yes\n",
    )
    .unwrap();

    // 1. Default `runtree inspect` runs design review (JSON in pipe)
    let design = cli_json(&repo, &state, &["inspect"], 0);
    assert_eq!(design["mode"], "design");
    assert_eq!(design["coverage"]["exhaustive"], true);
    assert_eq!(
        design["contexts"]["tier"]["records"]["production"]["mixedProtection"],
        true
    );
    assert!(
        design["observations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["kind"] == "mixedProtection")
    );

    // 2. `runtree inspect design --compact --json` emits minified summary
    let compact_raw = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "inspect",
            "design",
            "--compact",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(compact_raw.status.success());
    let compact_text = String::from_utf8_lossy(&compact_raw.stdout);
    assert_eq!(compact_text.lines().count(), 1);
    let compact_val: Value = serde_json::from_str(compact_text.trim()).unwrap();
    assert_eq!(compact_val["compact"], true);
    assert_eq!(compact_val["mode"], "design");

    // 3. `runtree --text inspect` emits concise human design review
    let text_out = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args(["--state-dir", state.to_str().unwrap(), "--text", "inspect"])
        .output()
        .unwrap();
    assert!(text_out.status.success());
    let text = String::from_utf8_lossy(&text_out.stdout);
    assert!(text.contains("Contexts"));
    assert!(text.contains("Establishes tier:"));
    assert!(text.contains("binds tier=staging"));
    assert!(text.contains("[Some choices require confirmation]"));
    assert!(text.contains("Representative valid commands"));

    // 4. `runtree inspect config --service api --env local` expands anchors, merges local override & redacts secrets
    let cfg = cli_json(
        &repo,
        &state,
        &["inspect", "config", "--service", "api", "--env", "local"],
        0,
    );
    assert_eq!(cfg["mode"], "config");
    assert_eq!(cfg["scope"], "environment");
    assert_eq!(cfg["config"]["dir"], "apps/api");
    assert_eq!(cfg["config"]["env"]["LOG_LEVEL"], "info");
    assert_eq!(cfg["config"]["env"]["LOCAL_OVERRIDE"], "yes");
    assert_eq!(cfg["config"]["env"]["API_SECRET"], "***REDACTED***");
    assert_eq!(cfg["layers"].as_array().unwrap().len(), 2);

    // 5. `runtree --text inspect config --service api --env local` emits YAML with layers header
    let yaml_out = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "--text",
            "inspect",
            "config",
            "--service",
            "api",
            "--env",
            "local",
        ])
        .output()
        .unwrap();
    assert!(yaml_out.status.success());
    let yaml_text = String::from_utf8_lossy(&yaml_out.stdout);
    assert!(yaml_text.starts_with("# Effective configuration (layers:"));
    assert!(yaml_text.contains("dir: apps/api"));
    assert!(!yaml_text.contains("super-secret-literal-12345"));
}

#[test]
fn dry_run_and_prelaunch_env_explain_show_planned_launch_route_overrides() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    fs::write(repo.join(".env"), "PORT=3100\nHOST=0.0.0.0\n").unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: route-preview
services:
  api:
    environments:
      local:
        command: ./serve-api
        route: true
        envFiles: [.env]
  worker:
    environments:
      local:
        command: ./serve-worker
        route: { mode: direct, appPort: 4100 }
        env:
          PORT: "3200"
"#,
    )
    .unwrap();

    // 1. Default start --dry-run shows effective launch values + structured launchOverrides
    let dry = cli_json(
        &repo,
        &state,
        &["start", "api=local", "worker=local", "--dry-run"],
        0,
    );
    assert!(dry.get("compact").is_none());
    assert_eq!(dry["services"]["api"]["env"]["PORT"], "<api-port>");
    assert_eq!(dry["services"]["api"]["env"]["HOST"], "127.0.0.1");
    assert_eq!(
        dry["services"]["api"]["launchOverrides"]["PORT"],
        serde_json::json!({
            "configured": "3100",
            "effective": "<api-port>",
            "source": "route.portVar",
            "provisional": true,
        })
    );
    assert_eq!(
        dry["services"]["api"]["launchOverrides"]["HOST"],
        serde_json::json!({
            "configured": "0.0.0.0",
            "effective": "127.0.0.1",
            "source": "route.bindHost",
            "provisional": false,
        })
    );
    // YAML env: PORT=3200 overridden by fixed route.appPort: 4100 also triggers runtimeNotes
    assert_eq!(dry["services"]["worker"]["env"]["PORT"], "4100");
    assert_eq!(
        dry["services"]["worker"]["launchOverrides"]["PORT"],
        serde_json::json!({
            "configured": "3200",
            "effective": "4100",
            "source": "route.portVar",
            "provisional": false,
        })
    );
    assert!(
        !dry["services"]["worker"]["runtimeNotes"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // 2. --dry-run --configured opts out and preserves configured inputs
    let cfg_dry = cli_json(
        &repo,
        &state,
        &[
            "start",
            "api=local",
            "worker=local",
            "--dry-run",
            "--configured",
        ],
        0,
    );
    assert_eq!(cfg_dry["configured"], true);
    assert_eq!(cfg_dry["services"]["api"]["env"]["PORT"], "3100");
    assert_eq!(cfg_dry["services"]["api"]["env"]["HOST"], "0.0.0.0");
    assert_eq!(cfg_dry["services"]["worker"]["env"]["PORT"], "3200");

    // 3. Pre-launch `env --explain PORT` and `HOST` show planned route overrides & bindHost provenance
    let trace_port = cli_json(
        &repo,
        &state,
        &[
            "env",
            "api",
            "--select",
            "api=local",
            "--explain",
            "PORT",
            "--json",
        ],
        0,
    );
    assert_eq!(trace_port["value"], "<api-port>");
    assert_eq!(trace_port["sources"][0]["source"], "planned.api.route.PORT");
    assert_eq!(
        trace_port["sources"][0]["previous"],
        "services.api.environments.local.envFiles[0].PORT"
    );

    let trace_host = cli_json(
        &repo,
        &state,
        &[
            "env",
            "api",
            "--select",
            "api=local",
            "--explain",
            "HOST",
            "--json",
        ],
        0,
    );
    assert_eq!(trace_host["value"], "127.0.0.1");
    assert_eq!(trace_host["sources"][0]["source"], "planned.api.route.HOST");
    assert_eq!(
        trace_host["sources"][0]["inputs"],
        serde_json::json!(["services.api.bindHost"])
    );

    let trace_cfg = cli_json(
        &repo,
        &state,
        &[
            "env",
            "api",
            "--select",
            "api=local",
            "--explain",
            "PORT",
            "--configured",
            "--json",
        ],
        0,
    );
    assert_eq!(trace_cfg["value"], "3100");
    assert_eq!(
        trace_cfg["sources"][0]["source"],
        "services.api.environments.local.envFiles[0].PORT"
    );
}

#[test]
fn worktree_setup_dry_run_reports_advisory_git_visibility_for_symlinks_and_copies() {
    let tmp = TempDir::new().unwrap();
    let main_repo = tmp.path().join("repo");
    let linked_wt = tmp.path().join("repo-feat");
    let state = tmp.path().join("state");
    fs::create_dir_all(main_repo.join("certs")).unwrap();
    run_git(&main_repo, &["init", "-q"]);
    run_git(&main_repo, &["config", "user.email", "test@example.test"]);
    run_git(&main_repo, &["config", "user.name", "Test"]);
    fs::write(main_repo.join(".gitignore"), "certs/*.pem\n").unwrap();
    fs::write(main_repo.join("tracked.txt"), "tracked\n").unwrap();
    fs::write(
        main_repo.join("runtree.yaml"),
        r#"
version: 1
project: git-vis
worktree:
  symlink: [certs]
services:
  app:
    environments:
      local: { command: ./run }
"#,
    )
    .unwrap();
    run_git(
        &main_repo,
        &["add", ".gitignore", "tracked.txt", "runtree.yaml"],
    );
    run_git(&main_repo, &["commit", "-q", "-m", "init"]);
    // Create ignored cert file only in main checkout
    fs::write(main_repo.join("certs/dev.pem"), "CERT").unwrap();
    run_git(
        &main_repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feat",
            linked_wt.to_str().unwrap(),
        ],
    );

    // 1. Symlinking `certs` directory warns untracked because `.gitignore` only ignores `certs/*.pem`
    let sym_dir = cli_json(&linked_wt, &state, &["wt", "setup", "--dry-run"], 0);
    let vis = sym_dir["gitVisibility"].as_array().unwrap();
    assert_eq!(vis.len(), 1);
    assert_eq!(vis[0]["path"], "certs");
    assert_eq!(vis[0]["operation"], "symlink");
    assert_eq!(vis[0]["status"], "untracked");
    assert!(
        vis[0]["message"]
            .as_str()
            .unwrap()
            .contains("individual ignored files")
    );

    // 2. Compact output returns single-line minified JSON including gitVisibility
    let compact_raw = Command::new(runtree_bin())
        .current_dir(&linked_wt)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "wt",
            "setup",
            "--dry-run",
            "--compact",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(compact_raw.status.success());
    let compact_text = String::from_utf8_lossy(&compact_raw.stdout);
    assert_eq!(compact_text.lines().count(), 1);
    let compact_json: Value = serde_json::from_str(compact_text.trim()).unwrap();
    assert_eq!(compact_json["compact"], true);
    assert_eq!(compact_json["gitVisibility"].as_array().unwrap().len(), 1);

    // 3. Switching to per-file symlink (`certs/dev.pem`) is clean (zero gitVisibility warnings)
    fs::write(
        linked_wt.join("runtree.yaml"),
        r#"
version: 1
project: git-vis
worktree:
  symlink: [certs/dev.pem]
services:
  app:
    environments:
      local: { command: ./run }
"#,
    )
    .unwrap();
    let sym_file = cli_json(&linked_wt, &state, &["wt", "setup", "--dry-run"], 0);
    assert!(sym_file.get("gitVisibility").is_none());

    // 4. Copying `certs` directory containing only ignored `dev.pem` is also clean (no false positive)
    fs::write(
        linked_wt.join("runtree.yaml"),
        r#"
version: 1
project: git-vis
worktree:
  copy: [certs]
services:
  app:
    environments:
      local: { command: ./run }
"#,
    )
    .unwrap();
    let copy_dir = cli_json(&linked_wt, &state, &["wt", "setup", "--dry-run"], 0);
    assert!(copy_dir.get("gitVisibility").is_none());

    // 5. Force-copying over a tracked file warns `tracked`
    fs::write(
        linked_wt.join("runtree.yaml"),
        r#"
version: 1
project: git-vis
worktree:
  copy: [tracked.txt]
services:
  app:
    environments:
      local: { command: ./run }
"#,
    )
    .unwrap();
    let copy_tracked = cli_json(
        &linked_wt,
        &state,
        &["wt", "setup", "--dry-run", "--force"],
        0,
    );
    let vis_tracked = copy_tracked["gitVisibility"].as_array().unwrap();
    assert_eq!(vis_tracked.len(), 1);
    assert_eq!(vis_tracked[0]["status"], "tracked");
}

#[test]
fn status_tracks_ephemeral_last_verify_partial_retries_and_restart_staleness() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _daemon = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let flag_b = repo.join("check_b_ok");
    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: verify-track
services:
  app:
    environments:
      local:
        command: "python3 -c 'import time; time.sleep(60)'"
        ready:
          command: "true"
        verify:
          check_a:
            command: "true"
          check_b:
            command: "test -f '{}'"
"#,
            flag_b.display()
        ),
    )
    .unwrap();

    // 1. Initial start fails check_b and retains the run
    let start_err = cli_json(&repo, &state, &["start", "app=local", "--compact"], 6);
    assert_eq!(start_err["error"]["code"], "VERIFY_FAILED");
    let run_id = start_err["error"]["details"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // 2. Passive status immediately reveals startupReadiness and failed lastVerify on retained run
    let st1 = cli_json(
        &repo,
        &state,
        &["status", "--id", &run_id, "--active", "--compact"],
        0,
    );
    let dep1 = &st1["deployments"][0];
    assert_eq!(dep1["services"]["app"]["startupReadiness"], "passed");
    assert_eq!(dep1["lastVerify"]["status"], "failed");
    assert_eq!(dep1["lastVerify"]["passed"], 1);
    assert_eq!(dep1["lastVerify"]["failed"], 1);
    assert_eq!(dep1["lastVerify"]["configured"], 2);
    assert_eq!(
        dep1["lastVerify"]["failedChecks"],
        serde_json::json!(["app.check_b"])
    );
    assert!(dep1["lastVerify"].get("stale").is_none());

    // 3. Fix check_b and run targeted verify --check app.check_b -> merges to passed (2/2)
    fs::write(&flag_b, "ok").unwrap();
    let v_ok = cli_json(
        &repo,
        &state,
        &["verify", "--id", &run_id, "--check", "app.check_b"],
        0,
    );
    assert_eq!(v_ok["passed"], 1);
    let st2 = cli_json(
        &repo,
        &state,
        &["status", "--id", &run_id, "--active", "--compact"],
        0,
    );
    assert_eq!(st2["deployments"][0]["lastVerify"]["status"], "passed");
    assert_eq!(st2["deployments"][0]["lastVerify"]["passed"], 2);
    assert_eq!(st2["deployments"][0]["lastVerify"]["failed"], 0);

    // 4. Targeted restart skips verify and marks lastVerify stale
    cli_json(
        &repo,
        &state,
        &["restart", "app", "--id", &run_id, "--compact"],
        0,
    );
    let st3 = cli_json(
        &repo,
        &state,
        &["status", "--id", &run_id, "--active", "--compact"],
        0,
    );
    assert_eq!(st3["deployments"][0]["lastVerify"]["stale"], true);
    assert_eq!(
        st3["deployments"][0]["lastVerify"]["staleReason"],
        "service-restarted"
    );

    // 4b. A partial targeted verify after restart keeps stale true until all checks are re-run
    cli_json(
        &repo,
        &state,
        &["verify", "--id", &run_id, "--check", "app.check_b"],
        0,
    );
    let st3b = cli_json(
        &repo,
        &state,
        &["status", "--id", &run_id, "--active", "--compact"],
        0,
    );
    assert_eq!(st3b["deployments"][0]["lastVerify"]["stale"], true);

    // 5. Full verify clears staleness
    cli_json(&repo, &state, &["verify", "--id", &run_id], 0);
    let st4 = cli_json(
        &repo,
        &state,
        &["status", "--id", &run_id, "--active", "--compact"],
        0,
    );
    assert_eq!(st4["deployments"][0]["lastVerify"]["status"], "passed");
    assert!(st4["deployments"][0]["lastVerify"].get("stale").is_none());

    cli_json(&repo, &state, &["stop", "--id", &run_id], 0);
}

#[test]
fn compact_json_contracts_hold_across_lifecycle_and_inspection_commands() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _daemon = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    let proxy_port = free_port();

    // Minimal Python HTTP server serving 200 on /ok and 500 on /bad
    install_loopback_server(&repo);
    fs::write(
        repo.join("srv.py"),
        r#"import http.server, os
from loopback import serve
port = int(os.environ["PORT"])
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/ok":
            self.send_response(200)
            self.send_header("X-Demo", "yes")
            self.end_headers()
            self.wfile.write(b"ok")
        else:
            self.send_response(500)
            self.end_headers()
            self.wfile.write(b"bad")
    def log_message(self, *args): pass
serve(port, H)
"#,
    )
    .unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: compact-demo
routing:
  mode: direct
  port: {proxy_port}
  https: false
services:
  app:
    environments:
      local:
        command: "python3 srv.py"
        route: true
        ready:
          http: "{{{{ origin }}}}/ok"
          status: 200
        verify:
          http_ok:
            http: "{{{{ origin }}}}/ok"
            status: 200
            responseHeaders:
              x-demo: "yes"
          http_bad:
            http: "{{{{ origin }}}}/bad"
            status: 200
"#
        ),
    )
    .unwrap();

    let run_compact_raw = |args: &[&str], expected_code: i32| -> (String, Value) {
        let out = Command::new(runtree_bin())
            .current_dir(&repo)
            .env_remove("RUNTREE_DAEMON_SOCKET")
            .args(["--state-dir", state.to_str().unwrap()])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(expected_code),
            "unexpected exit for {args:?}: stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8(out.stdout).unwrap();
        let val: Value = serde_json::from_str(&stdout).unwrap();
        (stdout, val)
    };

    for args in [
        vec!["explain", "app=local", "--compact", "--json"],
        vec!["inspect", "design", "--compact", "--json"],
        vec![
            "inspect",
            "config",
            "--service",
            "app",
            "--env",
            "local",
            "--compact",
            "--json",
        ],
        vec!["wt", "setup", "--dry-run", "--compact", "--json"],
        vec!["start", "app=local", "--dry-run", "--compact", "--json"],
        vec!["doctor", "--compact", "--json"],
    ] {
        let (stdout, val) = run_compact_raw(&args, 0);
        assert_eq!(val["ok"], true, "failed ok for {args:?}");
        assert_eq!(val["compact"], true, "missing compact:true for {args:?}");
        assert_eq!(
            stdout.trim().lines().count(),
            1,
            "expected minified single-line JSON for {args:?}: {stdout}"
        );
    }

    // Start without verify so we can exercise both passing and failing verify --compact
    let (start_raw, started) = run_compact_raw(
        &["start", "app=local", "--no-verify", "--compact", "--json"],
        0,
    );
    assert_eq!(started["compact"], true);
    assert_eq!(start_raw.trim().lines().count(), 1);
    let run_id = started["id"].as_str().unwrap().to_string();

    let (status_raw, status) = run_compact_raw(
        &["status", "--id", &run_id, "--active", "--compact", "--json"],
        0,
    );
    assert_eq!(status["compact"], true);
    assert_eq!(status_raw.trim().lines().count(), 1);

    // Passing verify --compact omits verbose timing on passing check
    let (v_ok_raw, v_ok) = run_compact_raw(
        &[
            "verify",
            "--id",
            &run_id,
            "--check",
            "app.http_ok",
            "--compact",
            "--json",
        ],
        0,
    );
    assert_eq!(v_ok["compact"], true);
    assert_eq!(v_ok_raw.trim().lines().count(), 1);
    assert_eq!(v_ok["passed"], 1);
    assert!(v_ok["checks"][0].get("timing").is_none());

    // Failing verify --compact keeps timing on failing check and strips timing on passing check
    let (_, v_fail) = run_compact_raw(&["verify", "--id", &run_id, "--compact", "--json"], 6);
    assert_eq!(v_fail["ok"], false);
    assert_eq!(v_fail["error"]["code"], "VERIFY_FAILED");
    let checks = v_fail["error"]["details"]["checks"].as_array().unwrap();
    let ok_check = checks.iter().find(|c| c["id"] == "app.http_ok").unwrap();
    let bad_check = checks.iter().find(|c| c["id"] == "app.http_bad").unwrap();
    assert!(ok_check.get("timing").is_none());
    assert!(bad_check["timing"]["totalMs"].is_u64());

    let (rs_raw, rs) = run_compact_raw(
        &["restart", "app", "--id", &run_id, "--compact", "--json"],
        0,
    );
    assert_eq!(rs["compact"], true);
    assert_eq!(rs_raw.trim().lines().count(), 1);

    // Stop --compact omits raw nulls and exposes selections/environment/ownership
    let (stop_raw, stopped) = run_compact_raw(&["stop", "--id", &run_id, "--compact", "--json"], 0);
    assert_eq!(stopped["compact"], true);
    assert_eq!(stop_raw.trim().lines().count(), 1);
    assert_eq!(stopped["selections"]["app"], "local");
    let svc = &stopped["services"]["app"];
    assert_eq!(svc["action"], "stopped");
    assert_eq!(svc["environment"], "local");
    assert_eq!(svc["ownership"], "managed");
    assert!(svc.get("url").is_none());
    assert!(svc.get("port").is_none());
    assert!(svc.get("pid").is_none());
    assert!(svc.get("runnerPaneId").is_none());

    // Start again and test stop --all --compact
    run_compact_raw(
        &["start", "app=local", "--no-verify", "--compact", "--json"],
        0,
    );
    let (stop_all_raw, stopped_all) = run_compact_raw(&["stop", "--all", "--compact", "--json"], 0);
    assert_eq!(stopped_all["compact"], true);
    assert_eq!(stop_all_raw.trim().lines().count(), 1);
    let first_stopped = &stopped_all["stopped"][0];
    assert_eq!(first_stopped["selections"]["app"], "local");
    assert_eq!(first_stopped["services"]["app"]["environment"], "local");
    assert!(first_stopped["services"]["app"].get("pid").is_none());
}

#[test]
fn doctor_compact_validates_all_presets_identically_to_full_doctor() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: doctor-parity
defaultPreset: good
presets:
  good:
    app: local
  broken:
    app: bad
services:
  app:
    environments:
      local:
        command: "true"
      bad:
        command: "true"
        env:
          BAD_JSON: "not-valid-json"
        envJsonPatch:
          BAD_JSON:
            key: "val"
"#,
    )
    .unwrap();

    let full = cli_json(&repo, &state, &["doctor", "--json"], 0);
    let compact = cli_json(&repo, &state, &["doctor", "--compact", "--json"], 0);

    assert_eq!(full["healthy"], compact["healthy"]);
    assert!(
        full["checks"]["envErrorsByEnv"].get("broken").is_some(),
        "full doctor should report broken preset: {full}"
    );
    let warnings = compact["warnings"].as_array().unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w["selection"].as_str() == Some("broken")),
        "compact doctor should also validate and report broken preset: {compact}"
    );
}

#[test]
fn literal_prerequisite_templates_and_anchored_skip_if_reused_errors_are_clear_and_grouped() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();

    // 1. Anchored `skipIfReused: true` merged into 8 environments collapses into 1 grouped error
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: anchor-err
services:
  db:
    environments:
      e1: &db_base
        command: ./tunnel 1
        prerequisites:
          auth:
            command: "test -n \"${CLOUD_PROFILE:-ok}\""
            skipIfReused: true
      e2: { <<: *db_base, command: ./tunnel 2 }
      e3: { <<: *db_base, command: ./tunnel 3 }
      e4: { <<: *db_base, command: ./tunnel 4 }
      e5: { <<: *db_base, command: ./tunnel 5 }
      e6: { <<: *db_base, command: ./tunnel 6 }
      e7: { <<: *db_base, command: ./tunnel 7 }
      e8: { <<: *db_base, command: ./tunnel 8 }
"#,
    )
    .unwrap();
    let err = cli_json(&repo, &state, &["explain", "db=e1"], 2);
    assert_eq!(err["error"]["code"], "CONFIG_INVALID");
    let issues = err["error"]["details"]["issues"].as_array().unwrap();
    assert_eq!(
        issues.len(),
        1,
        "expected 8 anchored copies grouped into 1 issue: {err}"
    );
    let affected = issues[0]["affectedPaths"].as_array().unwrap();
    assert_eq!(affected.len(), 8, "{issues:?}");
    assert!(
        err["error"]["message"]
            .as_str()
            .unwrap()
            .contains("7 other anchored paths"),
        "{err}"
    );
    assert!(
        err["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("service ID string"),
        "{err}"
    );

    // 2. Templated prerequisite command & file fail at config load with TEMPLATE_NOT_SUPPORTED
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: prereq-tpl
contexts:
  tier:
    alpha: {}
services:
  app:
    environments:
      local:
        command: ./run
        bind: { tier: alpha }
        prerequisites:
          cfg:
            command: "test -f settings.{{ contexts.tier.name }}"
"#,
    )
    .unwrap();
    let tpl_err = cli_json(&repo, &state, &["explain", "app=local"], 2);
    assert_eq!(tpl_err["error"]["code"], "TEMPLATE_NOT_SUPPORTED");
    assert!(
        tpl_err["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("prepare"),
        "{tpl_err}"
    );
    assert!(
        !tpl_err.to_string().contains("settings."),
        "must not echo raw command input: {tpl_err}"
    );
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
        let out = Command::new(runtree_bin())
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
fn verify_failure_orders_failed_checks_first_and_dry_run_aligns_origin_url_and_inputs() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _daemon = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let proxy_port = free_port();

    install_loopback_server(&repo);
    fs::write(
        repo.join("srv.py"),
        r#"import http.server, os
from loopback import serve
port = int(os.environ["PORT"])
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path in ("/a", "/b"):
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"ok")
        else:
            self.send_response(503)
            self.end_headers()
            self.wfile.write(b"fail")
    def log_message(self, *args): pass
serve(port, H)
"#,
    )
    .unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: phase-order
routing:
  mode: direct
  port: {proxy_port}
  https: false
services:
  app:
    environments:
      local:
        command: "python3 srv.py"
        route:
          path: /app
        prerequisites:
          py:
            command: "python3 --version"
        ready:
          http: "{{{{ origin }}}}/a"
          status: 200
        verify:
          a_pass:
            http: "{{{{ origin }}}}/a"
            status: 200
          b_pass:
            http: "{{{{ origin }}}}/b"
            status: 200
          z_fail:
            http: "{{{{ origin }}}}/fail"
            status: 200
"#
        ),
    )
    .unwrap();

    // 1. explain --compact & --text expose prerequisite and verify counts
    let exp_compact = cli_json(&repo, &state, &["explain", "app=local", "--compact"], 0);
    assert_eq!(exp_compact["prerequisitesCount"], 1);
    assert_eq!(exp_compact["verifyCount"], 3);
    assert!(exp_compact.get("preset").is_none());

    let exp_text = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "explain",
            "app=local",
            "--text",
        ])
        .output()
        .unwrap();
    let exp_stdout = String::from_utf8_lossy(&exp_text.stdout);
    assert!(
        exp_stdout.contains("Checks (prerequisites): 1 configured"),
        "{exp_stdout}"
    );
    assert!(
        exp_stdout.contains("Checks (verify): 3 configured"),
        "{exp_stdout}"
    );

    // 2. Full start --dry-run aligns top-level originUrl with compact dry-run & exposes validation.inputs
    let dry_full = cli_json(&repo, &state, &["start", "app=local", "--dry-run"], 0);
    let dry_compact = cli_json(
        &repo,
        &state,
        &["start", "app=local", "--dry-run", "--compact"],
        0,
    );
    assert!(dry_compact.get("preset").is_none());
    assert_eq!(
        dry_full["services"]["app"]["originUrl"],
        dry_compact["services"]["app"]["originUrl"]
    );
    assert_eq!(
        dry_full["services"]["app"]["url"],
        "http://localhost:<app-port>/app"
    );
    assert_eq!(
        dry_full["services"]["app"]["originUrl"],
        "http://localhost:<app-port>"
    );
    assert!(dry_full["validation"]["inputs"]["checked"].is_array());
    assert!(dry_full["validation"]["inputs"]["configured"].is_array());
    assert!(dry_full["validation"]["inputs"]["unchecked"].is_array());

    // 3. VERIFY_FAILED puts z_fail (failing) at index 0 with full timing, and strips timing on a_pass/b_pass
    let fail = cli_json(&repo, &state, &["start", "app=local", "--compact"], 6);
    assert_eq!(fail["error"]["code"], "VERIFY_FAILED");
    let run_id = fail["error"]["details"]["id"].as_str().unwrap().to_string();
    let checks = fail["error"]["details"]["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 3);
    assert_eq!(checks[0]["id"], "app.z_fail");
    assert_eq!(checks[0]["ok"], false);
    assert!(checks[0]["timing"]["totalMs"].is_u64());
    assert_eq!(checks[1]["ok"], true);
    assert!(checks[1].get("timing").is_none());
    assert_eq!(checks[2]["ok"], true);
    assert!(checks[2].get("timing").is_none());

    // Standalone verify failure also orders failing check first
    let v_fail = cli_json(&repo, &state, &["verify", "--id", &run_id], 6);
    let v_checks = v_fail["error"]["details"]["checks"].as_array().unwrap();
    assert_eq!(v_checks[0]["id"], "app.z_fail");
    assert!(v_checks[0]["timing"]["totalMs"].is_u64());
    assert!(v_checks[1].get("timing").is_none());

    cli_json(&repo, &state, &["stop", "--id", &run_id, "--compact"], 0);
}

#[test]
fn requires_and_launch_waves_are_aligned_across_explain_modes() {
    let dir = TempDir::new().unwrap();
    let state = dir.path().join("state");
    let repo = dir.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: waves-demo
services:
  editor:
    environments:
      local:
        command: echo editor
        prerequisites:
          shell: { command: "true" }
        verify:
          ok: { command: "true" }
  cutter:
    environments:
      knife:
        command: echo cutter
        requires: [editor]
  currency:
    environments:
      eur:
        exports: { code: EUR }
"#,
    )
    .unwrap();

    // Missing required peer fails with INCOMPLETE_SELECTION without auto-adding.
    let missing = cli_json(&repo, &state, &["explain", "cutter=knife"], 2);
    assert_eq!(missing["error"]["code"], "INCOMPLETE_SELECTION");
    assert!(missing["error"]["details"]["missing"]["editor"].is_object());

    // Full explain JSON includes launchWaves, prerequisitesCount, verifyCount, and requires.
    let full = cli_json(
        &repo,
        &state,
        &["explain", "cutter=knife", "editor=local", "currency=eur"],
        0,
    );
    assert_eq!(
        full["launchWaves"],
        serde_json::json!([["cutter", "editor"]])
    );
    assert_eq!(full["prerequisitesCount"], 1);
    assert_eq!(full["verifyCount"], 1);
    assert_eq!(
        full["services"]["cutter"]["requires"],
        serde_json::json!(["editor"])
    );

    // Compact explain JSON agrees with full explain JSON.
    let compact = cli_json(
        &repo,
        &state,
        &[
            "explain",
            "cutter=knife",
            "editor=local",
            "currency=eur",
            "--compact",
        ],
        0,
    );
    assert_eq!(compact["launchWaves"], full["launchWaves"]);
    assert_eq!(compact["prerequisitesCount"], 1);
    assert_eq!(compact["verifyCount"], 1);
    assert_eq!(
        compact["services"]["cutter"]["requires"],
        serde_json::json!(["editor"])
    );

    // Show startup order separately from services that need no process.
    let text = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "explain",
            "cutter=knife",
            "editor=local",
            "currency=eur",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(text.status.success());
    let stdout = String::from_utf8_lossy(&text.stdout);
    assert!(
        stdout.contains("Startup order: cutter, editor (parallel)"),
        "{stdout}"
    );
    assert!(
        stdout.contains("No process to start: currency (configuration)"),
        "{stdout}"
    );
    assert!(
        stdout.contains("cutter requires: editor (selection only)"),
        "{stdout}"
    );
}

#[test]
fn dry_run_text_and_json_show_provenance_exports_hydration_and_redaction() {
    let dir = TempDir::new().unwrap();
    let state = dir.path().join("state");
    let main_repo = dir.path().join("main");
    let wt_repo = dir.path().join("feat");
    fs::create_dir_all(main_repo.join("certs")).unwrap();
    run_git(&main_repo, &["init", "-b", "main"]);
    run_git(&main_repo, &["config", "user.email", "test@example.test"]);
    run_git(&main_repo, &["config", "user.name", "Test"]);
    fs::write(main_repo.join(".gitignore"), ".env.staging\ncerts/\n").unwrap();
    fs::write(
        main_repo.join(".env.staging"),
        "PORT=3100\nPROFILE=eu-default\nAPI_TOKEN=super-secret-canary\n",
    )
    .unwrap();
    fs::write(main_repo.join("certs/local.pem"), "CERT").unwrap();
    fs::write(
        main_repo.join("runtree.yaml"),
        r#"
version: 1
project: dry-preview
routing: { mode: direct, host: 127.0.0.1 }
worktree:
  copy: [.env.staging]
  symlink: [certs/local.pem]
services:
  db:
    environments:
      us:
        exports: { region: us }
  api:
    environments:
      local:
        command: echo serve --port {{ port }}
        route: true
        envFiles: [.env.staging]
        secrets: [API_TOKEN]
        env:
          REGION: "{{ services.db.exports.region }}"
        exports:
          urls: { eu: "https://eu.example.test", us: "https://us.example.test" }
        exportsPatch:
          urls:
            "{{ services.db.exports.region }}": "{{ origin }}"
"#,
    )
    .unwrap();
    run_git(&main_repo, &["add", ".gitignore", "runtree.yaml"]);
    run_git(&main_repo, &["commit", "-m", "init"]);
    run_git(
        &main_repo,
        &["worktree", "add", "-b", "feat", wt_repo.to_str().unwrap()],
    );

    // 1. Full dry-run --text shows pending hydration, exports, provenance-tagged env, redaction, and boundary.
    let txt = Command::new(runtree_bin())
        .current_dir(&wt_repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "start",
            "api=local",
            "db=us",
            "--dry-run",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(
        txt.status.success(),
        "{}",
        String::from_utf8_lossy(&txt.stderr)
    );
    let stdout = String::from_utf8_lossy(&txt.stdout);
    assert!(
        stdout.contains("Worktree files to prepare before startup:"),
        "{stdout}"
    );
    assert!(stdout.contains("copy:    .env.staging"), "{stdout}");
    assert!(stdout.contains("symlink: certs/local.pem"), "{stdout}");
    assert!(stdout.contains("exports:"), "{stdout}");
    assert!(
        stdout.contains("PROFILE=eu-default  [envFile: .env.staging (pending setup)]"),
        "{stdout}"
    );
    assert!(
        stdout.contains("REGION=us  [env ← services.db.exports.region]"),
        "{stdout}"
    );
    assert!(stdout.contains("API_TOKEN=***REDACTED***"), "{stdout}");
    assert!(!stdout.contains("super-secret-canary"), "{stdout}");
    assert!(
        stdout.contains("Boundary: shows inputs supplied by runtree"),
        "{stdout}"
    );

    // 2. Compact dry-run --text omits full env listing.
    let compact_txt = Command::new(runtree_bin())
        .current_dir(&wt_repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "start",
            "api=local",
            "db=us",
            "--dry-run",
            "--compact",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(compact_txt.status.success());
    let compact_out = String::from_utf8_lossy(&compact_txt.stdout);
    assert!(!compact_out.contains("env (effective):"), "{compact_out}");

    // 3. Full dry-run --json includes exports, envSources, loadedEnvFiles, and consistent validation.inputs.
    let dry_full = cli_json(
        &wt_repo,
        &state,
        &["start", "api=local", "db=us", "--dry-run"],
        0,
    );
    assert_eq!(
        dry_full["services"]["api"]["envSources"]["PROFILE"],
        "envFile: .env.staging (pending setup)"
    );
    assert_eq!(
        dry_full["services"]["api"]["envSources"]["REGION"],
        "env ← services.db.exports.region"
    );
    assert_eq!(
        dry_full["services"]["api"]["exports"]["urls"]["us"],
        "http://127.0.0.1:<api-port>"
    );
    assert!(!dry_full.to_string().contains("super-secret-canary"));

    let dry_compact = cli_json(
        &main_repo,
        &state,
        &["start", "api=local", "db=us", "--dry-run", "--compact"],
        0,
    );
    for key in ["checked", "configured", "deferred", "unchecked"] {
        assert!(
            dry_compact["validation"]["inputs"][key].is_array(),
            "missing validation.inputs.{key} in compact dry-run: {}",
            dry_compact["validation"]
        );
    }
}

#[test]
fn inspect_diff_compares_selections_with_provenance_redaction_and_pipe_safety() {
    let dir = TempDir::new().unwrap();
    let state = dir.path().join("state");
    let repo = dir.path().join("repo");
    fs::create_dir_all(repo.join("backend")).unwrap();
    fs::write(
        repo.join("backend/.env.staging"),
        "PROFILE=eu-default\nTLS_VERIFY=0\nAPI_SECRET=diff-secret-canary\n",
    )
    .unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: diff-demo
routing: { mode: direct, host: 127.0.0.1 }
contexts:
  tier:
    staging: { values: { urls: { eu: "https://eu.example.test", us: "https://us.example.test" } } }
services:
  db:
    environments:
      staging-eu:
        command: echo tunnel-eu
        bind: { tier: staging }
        ports: { pg: 5432 }
        exports: { region: eu }
      staging-us:
        command: echo tunnel-us
        bind: { tier: staging }
        ports: { pg: 5433 }
        exports: { region: us }
  api:
    environments:
      local:
        dir: backend
        command: echo serve --port {{ port }}
        route: true
        bind: { tier: null }
        envFiles: [.env.staging]
        secrets: [API_SECRET]
        env:
          DB_PORT: "{{ services.db.ports.pg }}"
          REGION: "{{ services.db.exports.region }}"
        exports:
          urls: "{{ contexts.tier.values.urls }}"
        exportsPatch:
          urls:
            "{{ services.db.exports.region }}": "{{ origin }}"
"#,
    )
    .unwrap();

    // Missing --vs fails with INVALID_SELECTION and helpful hint.
    let err = cli_json(
        &repo,
        &state,
        &["inspect", "diff", "api=local", "db=staging-eu"],
        2,
    );
    assert_eq!(err["error"]["code"], "INVALID_SELECTION");
    assert!(err["error"]["hint"].as_str().unwrap().contains("--vs"));

    // Text diff highlights changed inputs AND unchanged .env.staging keys without leaking secrets.
    let txt = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "inspect",
            "diff",
            "api=local",
            "db=staging-eu",
            "--vs",
            "api=local",
            "db=staging-us",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(
        txt.status.success(),
        "{}",
        String::from_utf8_lossy(&txt.stderr)
    );
    let stdout = String::from_utf8_lossy(&txt.stdout);
    assert!(stdout.contains("~ DB_PORT: 5432"), "{stdout}");
    assert!(stdout.contains("→ 5433"), "{stdout}");
    assert!(stdout.contains("~ REGION: eu"), "{stdout}");
    assert!(stdout.contains("→ us"), "{stdout}");
    assert!(
        stdout.contains("[envFile: backend/.env.staging]:"),
        "{stdout}"
    );
    assert!(stdout.contains("PROFILE"), "{stdout}");
    assert!(stdout.contains("TLS_VERIFY"), "{stdout}");
    assert!(stdout.contains("Boundary:"), "{stdout}");
    assert!(!stdout.contains("diff-secret-canary"), "{stdout}");

    // --service api --all --text prints redacted values for unchanged keys.
    let all_txt = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "inspect",
            "diff",
            "api=local",
            "db=staging-eu",
            "--vs",
            "api=local",
            "db=staging-us",
            "--service",
            "api",
            "--all",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(all_txt.status.success());
    let all_out = String::from_utf8_lossy(&all_txt.stdout);
    assert!(all_out.contains("PROFILE=eu-default"), "{all_out}");
    assert!(all_out.contains("TLS_VERIFY=0"), "{all_out}");
    assert!(all_out.contains("API_SECRET=***REDACTED***"), "{all_out}");
    assert!(!all_out.contains("diff-secret-canary"), "{all_out}");
    assert!(!all_out.contains("\ndb:"), "{all_out}");

    // Full and compact JSON modes work and preserve redaction.
    let full_json = cli_json(
        &repo,
        &state,
        &[
            "inspect",
            "diff",
            "api=local",
            "db=staging-eu",
            "--vs",
            "api=local",
            "db=staging-us",
        ],
        0,
    );
    assert_eq!(full_json["mode"], "diff");
    assert_eq!(full_json["services"]["api"]["status"], "changed");
    assert!(!full_json.to_string().contains("diff-secret-canary"));

    let compact_json = cli_json(
        &repo,
        &state,
        &[
            "inspect",
            "diff",
            "api=local",
            "db=staging-eu",
            "--vs",
            "api=local",
            "db=staging-us",
            "--compact",
        ],
        0,
    );
    assert_eq!(compact_json["compact"], true);
    assert_eq!(compact_json["mode"], "diff");

    // Closed stdout pipe exits 0 cleanly without panic.
    let (mut reader, writer) = std::io::pipe().unwrap();
    let child = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "inspect",
            "diff",
            "api=local",
            "db=staging-eu",
            "--vs",
            "api=local",
            "db=staging-us",
            "--text",
        ])
        .stdout(std::process::Stdio::from(writer))
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut one = [0u8; 1];
    let _ = std::io::Read::read(&mut reader, &mut one);
    drop(reader);
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(
        out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn optional_peer_references_cli_explain_dry_run_env_and_diff() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    fs::write(
        repo.join(".env"),
        "APP_URL=https://default.example.test:8080\nPUBLIC_URL=https://default.example.test:8080/p\n",
    )
    .unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: opt-cli
routing:
  mode: direct
services:
  web:
    environments:
      local:
        command: ./web --port {{ port }}
        route: true
        exports:
          publicUrl: "{{ origin }}/p"
  api:
    environments:
      local:
        command: ./api --port {{ port }}
        route: true
        envFiles: [.env]
        env:
          APP_URL: "{{ services.web?.origin ?? null }}"
          PUBLIC_URL: "{{ services.web?.exports.publicUrl ?? null }}"
          OTEL_ENDPOINT: "{{ services.collector?.origin ?? null }}"
  collector:
    environments:
      local:
        command: ./collector --port {{ port }}
        route: true
"#,
    )
    .unwrap();

    // 1. explain --text and --compact --json without optional peers.
    let exp_without = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "explain",
            "api=local",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(exp_without.status.success());
    let exp_without_txt = String::from_utf8_lossy(&exp_without.stdout);
    assert!(
        exp_without_txt.contains("api optionally reads: collector (not selected; fallback active), web (not selected; fallback active)"),
        "{exp_without_txt}"
    );

    let exp_with = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "explain",
            "api=local",
            "web=local",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(exp_with.status.success());
    let exp_with_txt = String::from_utf8_lossy(&exp_with.stdout);
    assert!(
        exp_with_txt.contains("collector (not selected; fallback active), web (selected)"),
        "{exp_with_txt}"
    );
    assert!(
        exp_with_txt.contains("web exports publicUrl → read by api"),
        "{exp_with_txt}"
    );

    let exp_compact = cli_json(&repo, &state, &["explain", "api=local", "--compact"], 0);
    assert_eq!(
        exp_compact["services"]["api"]["optionalReads"],
        serde_json::json!(["collector", "web"])
    );

    // 2. start --dry-run --text shows preserved envFile provenance without web, and selected provenance with web.
    let dry_without = Command::new(runtree_bin())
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
    assert!(dry_without.status.success());
    let dry_without_txt = String::from_utf8_lossy(&dry_without.stdout);
    assert!(
        dry_without_txt.contains(
            "APP_URL=https://default.example.test:8080  [envFile: .env (kept; web not selected)]"
        ),
        "{dry_without_txt}"
    );
    assert!(
        !dry_without_txt.contains("OTEL_ENDPOINT="),
        "{dry_without_txt}"
    );

    // 3. env --explain surfaces optionalNote when kept and coalesce when selected.
    let explain_kept = cli_json(
        &repo,
        &state,
        &[
            "env",
            "api",
            "--select",
            "api=local",
            "--explain",
            "APP_URL",
        ],
        0,
    );
    assert_eq!(
        explain_kept["sources"][0]["optionalNote"],
        serde_json::json!("kept; web not selected")
    );
    let explain_selected = cli_json(
        &repo,
        &state,
        &[
            "env",
            "api",
            "--select",
            "api=local",
            "--select",
            "web=local",
            "--explain",
            "APP_URL",
        ],
        0,
    );
    assert_eq!(
        explain_selected["sources"][0]["coalesce"],
        serde_json::json!("services.web?.origin")
    );

    // 4. inspect diff highlights APP_URL and PUBLIC_URL flipping between preserved .env and web origin/export.
    let diff_out = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "inspect",
            "diff",
            "api=local",
            "--vs",
            "api=local",
            "web=local",
            "--service",
            "api",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(diff_out.status.success());
    let diff_txt = String::from_utf8_lossy(&diff_out.stdout);
    assert!(diff_txt.contains("~ APP_URL:"), "{diff_txt}");
    assert!(diff_txt.contains("kept; web not selected"), "{diff_txt}");
    assert!(
        diff_txt.contains("env ← services.web?.origin"),
        "{diff_txt}"
    );
    assert!(diff_txt.contains("~ PUBLIC_URL:"), "{diff_txt}");
    assert!(
        diff_txt.contains("env ← services.web?.exports.publicUrl"),
        "{diff_txt}"
    );
}

#[test]
fn inspect_diff_flags_differing_redacted_secrets_without_leaking() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    fs::write(
        repo.join(".env.left"),
        "SAME_SECRET=shared-canary\nDIFF_SECRET=left-canary-111\n",
    )
    .unwrap();
    fs::write(
        repo.join(".env.right"),
        "SAME_SECRET=shared-canary\nDIFF_SECRET=right-canary-222\n",
    )
    .unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: secret-diff-cli
routing:
  mode: direct
services:
  api:
    environments:
      left:
        command: ./serve
        envFiles: [{ path: .env.left, secret: true }]
      right:
        command: ./serve
        envFiles: [{ path: .env.right, secret: true }]
"#,
    )
    .unwrap();

    let txt = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "inspect",
            "diff",
            "api=left",
            "--vs",
            "api=right",
            "--all",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(txt.status.success());
    let stdout = String::from_utf8_lossy(&txt.stdout);
    assert!(
        stdout.contains("~ DIFF_SECRET: ***REDACTED***")
            && stdout.contains("(redacted values differ)"),
        "{stdout}"
    );
    assert!(stdout.contains("SAME_SECRET=***REDACTED***"), "{stdout}");
    for canary in ["shared-canary", "left-canary-111", "right-canary-222"] {
        assert!(!stdout.contains(canary), "leaked {canary} in {stdout}");
    }

    let json = cli_json(
        &repo,
        &state,
        &["inspect", "diff", "api=left", "--vs", "api=right"],
        0,
    );
    assert_eq!(
        json["services"]["api"]["env"]["changed"][0]["key"],
        "DIFF_SECRET"
    );
    assert_eq!(
        json["services"]["api"]["env"]["changed"][0]["redactedDifference"],
        serde_json::json!(true)
    );
    let dumped = json.to_string();
    for canary in ["shared-canary", "left-canary-111", "right-canary-222"] {
        assert!(!dumped.contains(canary), "leaked {canary} in {dumped}");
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
    let mut doc_child = Command::new(runtree_bin())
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
    let mut comp_child = Command::new(runtree_bin())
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
        let out = Command::new(runtree_bin())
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
    let exp_coalesce = Command::new(runtree_bin())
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
    let dry_txt = Command::new(runtree_bin())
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
fn logs_summary_checkpoints_filters_ndjson_and_rollback_archive() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);

    let unused_port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: logobs
routing:
  enabled: false
services:
  api:
    environments:
      dev:
        secrets: [API_KEY]
        env:
          API_KEY: "secret-log-token-88"
        command: |
          sh -c '
            echo "GET /health 200"
            echo "{{\"level\":\"info\",\"msg\":\"boot\",\"token\":\"$API_KEY\"}}"
            echo "GET /health 200"
            echo "context-before-err"
            echo "ERROR: db timeout"
            echo "context-after-err"
            echo "READY_MARKER"
            sleep 30
          '
  worker:
    environments:
      dev:
        command: |
          sh -c '
            echo "worker started"
            sleep 30
          '
  flaky:
    environments:
      broken:
        command: |
          sh -c '
            echo "flaky boot log before rollback"
            exit 1
          '
        ready:
          tcp: "127.0.0.1:{unused_port}"
          timeout: 3s
"#
        ),
    )
    .unwrap();

    // 1. Start multi-service selection and wait for READY_MARKER via `--wait-for`
    let started = cli_json(&repo, &state, &["start", "api=dev", "worker=dev"], 0);
    let run_id = started["id"].as_str().unwrap().to_string();

    let waited = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "api",
            "--wait-for",
            "READY_MARKER",
            "--timeout",
            "5s",
        ],
        0,
    );
    assert_eq!(waited["settled"], true);
    assert_eq!(waited["service"], "api");
    assert!(waited.get("content").is_none());

    // Verify native JSON detection + provenance redaction on the structured JSON line
    let events = waited["events"].as_array().unwrap();
    let json_ev = events
        .iter()
        .find(|e| e.get("json").is_some())
        .expect("expected native parsed json event");
    assert_eq!(json_ev["json"]["msg"], "boot");
    assert_eq!(json_ev["json"]["token"], "***REDACTED***");
    assert!(!waited.to_string().contains("secret-log-token-88"));

    // 2. `--summary` returns factual per-service metrics for both services in JSON and --text
    let summary = cli_json(&repo, &state, &["logs", "--summary"], 0);
    assert_eq!(summary["runId"], run_id);
    assert!(summary["cursor"].as_u64().unwrap() > 0);
    let svcs = summary["services"].as_array().unwrap();
    assert_eq!(svcs.len(), 2);

    let summary_text = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "logs",
            "--summary",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(summary_text.status.success());
    let summary_str = String::from_utf8_lossy(&summary_text.stdout);
    assert!(summary_str.starts_with("# run="), "{summary_str}");
    assert!(summary_str.contains("api"), "{summary_str}");
    assert!(summary_str.contains("worker"), "{summary_str}");

    // 3. `--exclude` applies BEFORE `-n` tail cap and reports `excludedCount`
    let excluded = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "api",
            "--exclude",
            "/health",
            "-n",
            "10",
            "--no-collapse",
        ],
        0,
    );
    assert_eq!(excluded["excludedCount"], 2);
    assert!(!excluded.to_string().contains("/health"));

    // 4. `--grep` with `-B 1 -A 1` keeps context lines, and `--count` returns counts
    let ctx_logs = cli_json(
        &repo,
        &state,
        &["logs", "api", "--grep", "db timeout", "-B", "1", "-A", "1"],
        0,
    );
    let ctx_str = ctx_logs.to_string();
    assert!(ctx_str.contains("context-before-err"), "{ctx_str}");
    assert!(ctx_str.contains("ERROR: db timeout"), "{ctx_str}");
    assert!(ctx_str.contains("context-after-err"), "{ctx_str}");

    let counts = cli_json(
        &repo,
        &state,
        &["logs", "api", "--grep", "/health", "--count"],
        0,
    );
    assert!(counts["events"].as_array().unwrap().is_empty());
    assert_eq!(counts["counts"][0]["service"], "api");
    assert_eq!(counts["counts"][0]["count"], 2);

    // 5. `logs mark` + `logs marks` + `--since-mark` + `--text`
    let marked = cli_json(
        &repo,
        &state,
        &["logs", "mark", "before-repro", "--note", "repro checkpoint"],
        0,
    );
    assert_eq!(marked["mark"]["name"], "before-repro");
    let marks_list = cli_json(&repo, &state, &["logs", "marks"], 0);
    assert!(
        marks_list["marks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["name"] == "before-repro")
    );

    let text_logs = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "logs",
            "api",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(text_logs.status.success());
    let text_str = String::from_utf8_lossy(&text_logs.stdout);
    assert!(text_str.starts_with("# run="), "{text_str}");
    assert!(text_str.contains("ERROR: db timeout"), "{text_str}");

    // 6. Failed & rolled-back start preserves redacted logs in RollbackArchive!
    let failed = cli_json(&repo, &state, &["start", "flaky=broken"], 7);
    let failed_id = failed["error"]["details"]["id"].as_str().unwrap();
    let rolled_back_logs = cli_json(&repo, &state, &["logs", "--id", failed_id], 0);
    assert_eq!(rolled_back_logs["retainedAfterRollback"], true);
    assert!(
        rolled_back_logs
            .to_string()
            .contains("flaky boot log before rollback"),
        "{rolled_back_logs}"
    );

    // Clean teardown
    cli_json(&repo, &state, &["stop", "--all"], 0);
}

#[test]
fn logs_and_traffic_review_regressions() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let proxy_port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let unused_port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };

    fs::write(
        repo.join("shared_srv.py"),
        r#"
import http.server, os

class Handler(http.server.BaseHTTPRequestHandler):
    def address_string(self):
        return self.client_address[0]
    def log_message(self, format, *args):
        pass
    def do_GET(self):
        if self.path.startswith("/health"):
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"ok")
            return
        if self.path.startswith("/fail"):
            print("SHARED_FAIL_LOG_LINE", flush=True)
            self.send_response(503)
            self.end_headers()
            self.wfile.write(b"fail")
            return
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"ok")

port = int(os.environ["PORT"])
print("SHARED_READY", flush=True)
http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
"#,
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: regapp
routing:
  enabled: true
  https: false
  port: {proxy_port}
services:
  shared:
    environments:
      dev:
        scope: repository
        command: "python3 shared_srv.py"
        route:
          subdomain: shared
        ready:
          http: "{{{{ url }}}}/health"
          timeout: 10s
  api:
    environments:
      dev:
        dependsOn: [shared]
        secrets: [APP_SECRET, SECOND_SECRET]
        env:
          APP_SECRET: "reg-secret-alpha-11"
          SECOND_SECRET: "reg-secret-alpha-11"
        command: |
          python3 -c '
          import time, sys
          print("DUP_LINE", flush=True)
          print("DUP_LINE", flush=True)
          print("LONG_" + "x" * 2400 + "_END", flush=True)
          print("API_READY", flush=True)
          time.sleep(30)
          '
      alt:
        dependsOn: [shared]
        command: |
          sh -c 'echo "ALT_READY"; sleep 30'
  broken:
    environments:
      fail:
        command: |
          sh -c 'echo "BROKEN_LOG_LINE"; exit 1'
        ready:
          tcp: "127.0.0.1:{unused_port}"
          timeout: 2s
"#
        ),
    )
    .unwrap();

    // 1. Start two distinct runs sharing `shared=dev` (`scope: repository`).
    let run_a = cli_json(&repo, &state, &["start", "shared=dev", "api=dev"], 0);
    let run_a_id = run_a["id"].as_str().unwrap().to_string();
    let run_b = cli_json(&repo, &state, &["start", "shared=dev", "api=alt"], 0);
    let run_b_id = run_b["id"].as_str().unwrap().to_string();

    let _ = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "api",
            "--id",
            &run_a_id,
            "--wait-for",
            "API_READY",
            "--timeout",
            "5s",
        ],
        0,
    );

    // 2. Shared-service (`scope: repository`) proxy traffic is visible to BOTH Run A and Run B!
    let status = cli_json(
        &repo,
        &state,
        &["status", "--active", "--compact", "--id", &run_a_id],
        0,
    );
    let shared_url = status["deployments"][0]["services"]["shared"]["url"]
        .as_str()
        .unwrap()
        .to_string();
    let shared_host = shared_url
        .strip_prefix("http://")
        .unwrap()
        .split('/')
        .next()
        .unwrap()
        .to_string();
    let hit_fail = || -> String {
        use std::io::{Read, Write};
        let mut stream = std::net::TcpStream::connect(format!("127.0.0.1:{proxy_port}")).unwrap();
        let req = format!("GET /fail HTTP/1.1\r\nHost: {shared_host}\r\nConnection: close\r\n\r\n");
        stream.write_all(req.as_bytes()).unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        raw
    };
    let raw_resp = hit_fail();
    let server_timing_val = raw_resp
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("server-timing:"))
        .expect("expected Server-Timing header");
    let traceparent = server_timing_val
        .split("trace;desc=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_string();

    let traffic_a = cli_json(
        &repo,
        &state,
        &["traffic", "--id", &run_a_id, "--errors"],
        0,
    );
    let traffic_b = cli_json(
        &repo,
        &state,
        &["traffic", "--id", &run_b_id, "--errors"],
        0,
    );
    assert_eq!(
        traffic_a["records"].as_array().unwrap().len(),
        1,
        "{traffic_a}"
    );
    assert_eq!(
        traffic_b["records"].as_array().unwrap().len(),
        1,
        "{traffic_b}"
    );

    // 3. Passing W3C `Server-Timing: trace;desc` traceparent directly to `logs --request-id` works!
    let corr_tp = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "--id",
            &run_a_id,
            "--request-id",
            &traceparent,
            "--include-proxy",
        ],
        0,
    );
    assert!(
        corr_tp.to_string().contains("SHARED_FAIL_LOG_LINE"),
        "traceparent correlation should find shared log: {corr_tp}"
    );

    // 4. Invalid `--status` fails with INVALID_ARGS (exit 2), and mark validation rejects numeric & `..`.
    let bad_status = cli_json(
        &repo,
        &state,
        &["traffic", "--id", &run_a_id, "--status", "bogus"],
        2,
    );
    assert_eq!(bad_status["error"]["code"], "INVALID_ARGS");
    let bad_mark = cli_json(
        &repo,
        &state,
        &["logs", "mark", "12345", "--id", &run_a_id],
        2,
    );
    assert_eq!(bad_mark["error"]["code"], "INVALID_ARGS");
    let bad_mark2 = cli_json(
        &repo,
        &state,
        &["logs", "mark", "a..b", "--id", &run_a_id],
        2,
    );
    assert_eq!(bad_mark2["error"]["code"], "INVALID_ARGS");
    let bogus_marks = cli_json(
        &repo,
        &state,
        &["logs", "marks", "--id", "rt-does-not-exist"],
        3,
    );
    assert_eq!(bogus_marks["error"]["code"], "RUN_NOT_FOUND");

    // 5. `logs --plain` preserves duplicate lines and long >2 KiB lines untruncated!
    let plain_out = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "logs",
            "api",
            "--id",
            &run_a_id,
            "--plain",
        ])
        .output()
        .unwrap();
    assert!(plain_out.status.success());
    let plain_str = String::from_utf8_lossy(&plain_out.stdout);
    let dup_count = plain_str.lines().filter(|l| *l == "DUP_LINE").count();
    assert_eq!(
        dup_count, 2,
        "plain mode must not silently drop duplicate lines: {plain_str}"
    );
    assert!(
        plain_str.contains("_END"),
        "plain mode must not truncate >2KiB lines at 2048 bytes"
    );

    // 6. Failing `exec --capture-logs` attaches `capturedLogs` & `cursor` under `--json`,
    //    honors `--only-stderr`, and preserves exact exit code + clean stdout in non-JSON mode!
    let exec_fail_json = cli_json(
        &repo,
        &state,
        &[
            "exec",
            "--id",
            &run_a_id,
            "--capture-logs",
            "shared",
            "--settle",
            "150ms",
            "--only-stderr",
            "--",
            "python3",
            "-c",
            &format!(
                "import sys, urllib.request; print('STDOUT_SHOULD_HIDE'); print('STDERR_KEPT', file=sys.stderr); req=urllib.request.Request('http://127.0.0.1:{proxy_port}/fail', headers={{'Host':'{shared_host}'}}); \ntry:\n urllib.request.urlopen(req)\nexcept Exception:\n pass\nsys.exit(42)"
            ),
        ],
        7,
    );
    assert_eq!(exec_fail_json["error"]["code"], "EXEC_FAILED");
    let details = &exec_fail_json["error"]["details"];
    assert_eq!(details["processExitCode"], 42);
    assert!(
        details.get("stdout").is_none(),
        "--only-stderr must omit stdout: {details}"
    );
    assert!(details["stderr"].as_str().unwrap().contains("STDERR_KEPT"));
    assert!(details["cursor"].as_u64().is_some());
    assert!(
        details["capturedLogs"]
            .to_string()
            .contains("SHARED_FAIL_LOG_LINE"),
        "failing exec --capture-logs must still attach capturedLogs: {details}"
    );

    let exec_fail_text = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "--text",
            "exec",
            "--id",
            &run_a_id,
            "--capture-logs",
            "shared",
            "--settle",
            "100ms",
            "--only-stderr",
            "--",
            "sh",
            "-c",
            "echo OUT_HIDDEN; echo ERR_SHOWN >&2; exit 42",
        ])
        .output()
        .unwrap();
    assert_eq!(exec_fail_text.status.code(), Some(42));
    assert!(
        String::from_utf8_lossy(&exec_fail_text.stdout)
            .trim()
            .is_empty(),
        "non-JSON --only-stderr + --capture-logs must keep stdout empty"
    );
    let err_str = String::from_utf8_lossy(&exec_fail_text.stderr);
    assert!(err_str.contains("ERR_SHOWN"), "{err_str}");
    assert!(err_str.contains("# captured-logs"), "{err_str}");

    // 7. `logs -f --json` emits leading `kind: "meta"` frame + explicit `service` on events!
    let mut follow_child = ChildGuard::new(
        Command::new(runtree_bin())
            .current_dir(&repo)
            .env_remove("RUNTREE_DAEMON_SOCKET")
            .args([
                "--state-dir",
                state.to_str().unwrap(),
                "logs",
                "api",
                "--id",
                &run_a_id,
                "-f",
                "--json",
            ])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut reader =
        std::io::BufReader::new(follow_child.0.as_mut().unwrap().stdout.take().unwrap());
    let mut first_line = String::new();
    let mut second_line = String::new();
    use std::io::BufRead as _;
    reader.read_line(&mut first_line).unwrap();
    reader.read_line(&mut second_line).unwrap();
    drop(follow_child);
    let meta_val: serde_json::Value = serde_json::from_str(first_line.trim()).unwrap();
    assert_eq!(meta_val["kind"], "meta");
    assert_eq!(meta_val["runId"], run_a_id);
    assert!(meta_val["baseTs"].as_str().is_some());
    let ev_val: serde_json::Value = serde_json::from_str(second_line.trim()).unwrap();
    assert_eq!(
        ev_val["service"], "api",
        "NDJSON stream must never hoist/omit service: {ev_val}"
    );

    // 8. `env --json` emits matching `secretDigests`, while `env --explain --json` omits `secretDigest`.
    let env_all = cli_json(
        &repo,
        &state,
        &["env", "api", "--id", &run_a_id, "--json"],
        0,
    );
    assert_eq!(
        env_all["secretDigests"]["APP_SECRET"],
        env_all["secretDigests"]["SECOND_SECRET"]
    );
    let env_exp = cli_json(
        &repo,
        &state,
        &[
            "env",
            "api",
            "--id",
            &run_a_id,
            "--explain",
            "APP_SECRET",
            "--json",
        ],
        0,
    );
    assert!(env_exp.get("secretDigest").is_none(), "{env_exp}");

    // 9. Rolled-back run is accessible via `prompt debug --id <failed-id>`!
    let failed = cli_json(&repo, &state, &["start", "broken=fail"], 7);
    let failed_id = failed["error"]["details"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let debug_prompt = cli_json(&repo, &state, &["prompt", "debug", "--id", &failed_id], 0);
    assert!(
        debug_prompt["prompt"]
            .as_str()
            .unwrap_or("")
            .contains("BROKEN_LOG_LINE"),
        "prompt debug --id should include rolled-back logs: {debug_prompt}"
    );

    cli_json(&repo, &state, &["stop", "--all"], 0);
}

#[test]
fn proxy_traffic_request_id_dual_correlation_verify_request_id_and_exec_capture_logs() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let proxy_port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };

    fs::write(
        repo.join("server.py"),
        r#"
import http.server, json, os, sys

class Handler(http.server.BaseHTTPRequestHandler):
    def address_string(self):
        return self.client_address[0]
    def log_message(self, format, *args):
        pass
    def do_GET(self):
        rid = self.headers.get("X-Request-Id", "")
        tp = self.headers.get("traceparent", "")
        probe = self.headers.get("x-runtree-probe", "")
        if self.path.startswith("/health"):
            self.send_response(200)
            self.end_headers()
            self.wfile.write(f"probe={probe}".encode())
            return
        if self.path.startswith("/boom"):
            print(json.dumps({"level": "error", "msg": "boom logged", "reqId": rid, "trace": tp}), flush=True)
            self.send_response(500)
            self.send_header("Content-Type", "text/plain")
            self.end_headers()
            self.wfile.write(b"internal failure")
            return
        if self.path.startswith("/zero-instr"):
            # Intentionally logs WITHOUT printing X-Request-Id or traceparent
            print("zero-instrumentation handler executed", flush=True)
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"ok")
            return
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"ok")

port = int(os.environ["PORT"])
print(f"listening on {port}", flush=True)
http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
"#,
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: corrapp
routing:
  enabled: true
  https: false
  port: {proxy_port}
services:
  api:
    environments:
      dev:
        command: "python3 server.py"
        route: true
        secrets: [QUERY_SECRET]
        env:
          QUERY_SECRET: "proxy-secret-token-77"
        ready:
          http: "{{{{ url }}}}/health"
          timeout: 10s
        verify:
          failing-endpoint:
            http: "{{{{ url }}}}/boom"
            status: 200
presets:
  dev:
    api: dev
defaultPreset: dev
"#
        ),
    )
    .unwrap();

    // 1. Start without verify so we can inspect proxy headers, traffic, and verify separately
    let started = cli_json(&repo, &state, &["start", "--no-verify", "--compact"], 0);
    assert!(
        started["cursor"].as_u64().is_some(),
        "start should emit baseline cursor: {started}"
    );
    let run_id = started["id"].as_str().unwrap().to_string();

    let status = cli_json(&repo, &state, &["status", "--active", "--compact"], 0);
    assert!(
        status["deployments"][0]["cursor"].as_u64().is_some(),
        "status --active --compact should emit baseline cursor: {status}"
    );
    let api_url = status["deployments"][0]["services"]["api"]["url"]
        .as_str()
        .unwrap()
        .to_string();
    let api_host = api_url
        .strip_prefix("http://")
        .unwrap()
        .split('/')
        .next()
        .unwrap()
        .to_string();

    // 2. Hit proxied /boom with secret query param; verify X-Request-Id & Server-Timing headers
    let http_get = |path: &str| -> (u16, std::collections::BTreeMap<String, String>) {
        use std::io::{Read, Write};
        let mut stream = std::net::TcpStream::connect(format!("127.0.0.1:{proxy_port}")).unwrap();
        let req = format!("GET {path} HTTP/1.1\r\nHost: {api_host}\r\nConnection: close\r\n\r\n");
        stream.write_all(req.as_bytes()).unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        let head = raw.split("\r\n\r\n").next().unwrap_or("");
        let mut lines = head.lines();
        let status = lines
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let mut headers = std::collections::BTreeMap::new();
        for l in lines {
            if let Some((k, v)) = l.split_once(':') {
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
        }
        (status, headers)
    };

    let (boom_status, boom_headers) = http_get("/boom?k=proxy-secret-token-77&ok=1");
    assert_eq!(boom_status, 500);
    let boom_rid = boom_headers
        .get("x-request-id")
        .expect("proxy must echo x-request-id")
        .clone();
    assert!(boom_rid.starts_with("rt_"), "{boom_rid}");
    let server_timing = boom_headers
        .get("server-timing")
        .expect("proxy must emit W3C Server-Timing");
    assert!(
        server_timing.contains("trace;desc=\"00-"),
        "{server_timing}"
    );

    // 3. `runtree traffic --errors` shows the 500 with scrubbed secret query param and excludes ready probes
    let traffic = cli_json(&repo, &state, &["traffic", "--errors"], 0);
    let recs = traffic["records"].as_array().unwrap();
    assert_eq!(recs.len(), 1, "{traffic}");
    assert_eq!(recs[0]["requestId"], boom_rid);
    assert_eq!(recs[0]["path"], "/boom?k=***REDACTED***&ok=1");
    assert!(!traffic.to_string().contains("proxy-secret-token-77"));

    // 4. `runtree logs --request-id <boom_rid>` correlates exact logged request ID
    let corr_boom = cli_json(
        &repo,
        &state,
        &["logs", "--request-id", &boom_rid, "--include-proxy"],
        0,
    );
    assert!(corr_boom.to_string().contains("boom logged"), "{corr_boom}");

    // 5. Hit zero-instrumentation endpoint & verify dual time-window correlation works!
    let (zero_status, zero_headers) = http_get("/zero-instr");
    assert_eq!(zero_status, 200);
    let zero_rid = zero_headers.get("x-request-id").unwrap().clone();
    let _ = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "api",
            "--wait-for",
            "zero-instrumentation handler executed",
            "--timeout",
            "3s",
        ],
        0,
    );
    let corr_zero = cli_json(&repo, &state, &["logs", "--request-id", &zero_rid], 0);
    assert!(
        corr_zero
            .to_string()
            .contains("zero-instrumentation handler executed"),
        "dual correlation should match zero-instrumentation endpoint by time window: {corr_zero}"
    );

    // 6. `runtree verify` failure includes `requestId`, `--request-id` hint, and bracketed `serviceLogs`
    let verify_fail = cli_json(&repo, &state, &["verify", "--id", &run_id], 6);
    let check_rid = verify_fail["error"]["details"]["checks"][0]["requestId"]
        .as_str()
        .expect("failing HTTP verify check should carry echoed requestId");
    assert!(check_rid.starts_with("rt_"), "{check_rid}");
    assert!(
        verify_fail["error"]["hint"]
            .as_str()
            .unwrap_or("")
            .contains(&format!("--request-id {check_rid}")),
        "{verify_fail}"
    );

    // 7. Bracketed `runtree exec --capture-logs all --settle 200ms --max-settle 1s --json`
    let exec_cap = cli_json(
        &repo,
        &state,
        &[
            "exec",
            "-s",
            "api",
            "--capture-logs",
            "all",
            "--settle",
            "200ms",
            "--max-settle",
            "1s",
            "--",
            "python3",
            "-c",
            &format!(
                "import urllib.request; req=urllib.request.Request('http://127.0.0.1:{proxy_port}/zero-instr', headers={{'Host':'{api_host}'}}); print(urllib.request.urlopen(req).read().decode())"
            ),
        ],
        0,
    );
    assert_eq!(exec_cap["exitCode"], 0);
    assert!(exec_cap["stdout"].as_str().unwrap().contains("ok"));
    assert!(exec_cap["cursor"].as_u64().is_some());
    assert!(
        exec_cap["capturedLogs"]
            .to_string()
            .contains("zero-instrumentation handler executed"),
        "bracketed exec --capture-logs should include correlated service logs: {exec_cap}"
    );

    // Clean teardown
    cli_json(&repo, &state, &["stop", "--all"], 0);
}

#[cfg(unix)]
fn write_executable_script(path: &Path, content: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, content).unwrap();
    let mut perms = fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).unwrap();
}

#[cfg(unix)]
#[test]
fn on_demand_remote_logs_env_contract_framing_filtering_and_redaction() {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as B64;

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    let _guard = DaemonGuard::for_state_dir(&state);

    let secret = "sibling-secret-tok/99+abc";
    let secret_b64 = B64.encode(secret.as_bytes());
    let secret_url = "sibling-secret-tok%2F99%2Babc";

    fs::write(repo.join(".env.web"), format!("SIBLING_SECRET={secret}\n")).unwrap();
    write_executable_script(
        &repo.join("fetch-logs"),
        &format!(
            r#"#!/bin/sh
echo "ENV_SVC=$RUNTREE_LOGS_SERVICE ENV_NAME=$RUNTREE_LOGS_ENVIRONMENT MODE=$RUNTREE_LOGS_MODE"
echo "SINCE=$RUNTREE_LOGS_SINCE EXPLICIT=${{RUNTREE_LOGS_SINCE_EXPLICIT:-UNSET}} SECS=$RUNTREE_LOGS_SINCE_SECONDS MS=$RUNTREE_LOGS_SINCE_MS LINES=$RUNTREE_LOGS_LINES"
echo "CUTOFF_RFC=$RUNTREE_LOGS_SINCE_RFC3339 EPOCH_S=$RUNTREE_LOGS_SINCE_EPOCH_S EPOCH_MS=$RUNTREE_LOGS_SINCE_EPOCH_MS"
echo "REQ=${{RUNTREE_LOGS_REQUEST_ID:-UNSET}} TRACE=${{RUNTREE_LOGS_TRACE_ID:-UNSET}}"
printf '\033[32mprogress 10%%\rprogress 100%% settled\033[0m\n'
echo "noise health-ping"
echo "context-before-error"
echo '{{"level":"error","reqId":"rt_123","raw":"{secret}","b64":"{secret_b64}","url":"https://x.test/?k={secret_url}"}}'
echo "context-after-error"
echo "repeated-remote-line"
echo "repeated-remote-line"
"#
        ),
    );
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: remote-contract
routing:
  enabled: false
services:
  web:
    environments:
      local:
        command: "sh -c 'echo web-ready; sleep 60'"
        envFiles:
          - path: .env.web
            secret: true
  api:
    environments:
      remote:
        url: "https://api.example.test"
        logs: ./fetch-logs
"#,
    )
    .unwrap();

    let started = cli_json(
        &repo,
        &state,
        &["start", "web=local", "api=remote", "--compact"],
        0,
    );
    let run_id = started["id"].as_str().unwrap().to_string();

    // 1. Default `--since` (`5m`, `RUNTREE_LOGS_SINCE_EXPLICIT` unset), ANSI/`\r` framing, native JSON,
    //    collapse, and run-wide multi-encoding redaction of sibling secret.
    let default_pull = cli_json(
        &repo,
        &state,
        &["logs", "api", "--id", &run_id, "--compact"],
        0,
    );
    assert_eq!(default_pull["source"], "on-demand");
    assert_eq!(default_pull["nextCursor"], 0);
    let raw_default = default_pull.to_string();
    assert!(
        raw_default.contains("ENV_SVC=api ENV_NAME=remote MODE=pull"),
        "{raw_default}"
    );
    assert!(
        raw_default.contains("SINCE=5m EXPLICIT=UNSET SECS=300 MS=300000 LINES=200"),
        "{raw_default}"
    );
    assert!(
        raw_default.contains("progress 100% settled"),
        "{raw_default}"
    );
    assert!(!raw_default.contains("progress 10%"), "{raw_default}");
    assert!(
        !raw_default.contains(secret),
        "raw secret leaked: {raw_default}"
    );
    assert!(
        !raw_default.contains(&secret_b64),
        "base64 secret leaked: {raw_default}"
    );
    assert!(
        !raw_default.contains(secret_url),
        "url-encoded secret leaked: {raw_default}"
    );
    assert!(raw_default.contains("***REDACTED***"), "{raw_default}");

    // Native JSON event decoded and redacted; consecutive duplicate collapsed with repeat=2.
    let events = default_pull["events"].as_array().unwrap();
    assert!(
        events.iter().any(|e| e
            .get("json")
            .is_some_and(|j| j["reqId"] == "rt_123" && j["raw"] == "***REDACTED***")),
        "{default_pull}"
    );
    assert!(
        events.iter().any(|e| e.get("text").and_then(Value::as_str)
            == Some("repeated-remote-line")
            && e["repeat"] == 2),
        "{default_pull}"
    );

    // 2. Explicit `--since 2m`, `-n 40`, and `--request-id rt_123`.
    let explicit_pull = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "api",
            "--id",
            &run_id,
            "--since",
            "2m",
            "-n",
            "40",
            "--request-id",
            "rt_123",
            "--compact",
        ],
        0,
    );
    assert_eq!(explicit_pull["source"], "on-demand");
    assert_eq!(explicit_pull["events"].as_array().unwrap().len(), 2);
    assert!(
        explicit_pull.to_string().contains("REQ=rt_123"),
        "{explicit_pull}"
    );

    // Verify `RUNTREE_LOGS_SINCE_EXPLICIT=1` and `SECS=120` when `--since 2m` is passed.
    let since_check = cli_json(
        &repo,
        &state,
        &[
            "logs", "api", "--id", &run_id, "--since", "2m", "-n", "40", "--grep", "SINCE=",
        ],
        0,
    );
    assert!(
        since_check
            .to_string()
            .contains("SINCE=2m EXPLICIT=1 SECS=120 MS=120000 LINES=40"),
        "{since_check}"
    );

    // 3. `--exclude`, `--grep -C 1`, `--count`, `--max-bytes`, and `--plain`.
    let grep_ctx = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "api",
            "--id",
            &run_id,
            "--exclude",
            "health-ping",
            "--grep",
            "rt_123",
            "-C",
            "1",
        ],
        0,
    );
    assert_eq!(grep_ctx["excludedCount"], 1);
    let ctx_str = grep_ctx.to_string();
    assert!(
        ctx_str.contains("context-before-error") && ctx_str.contains("context-after-error"),
        "{ctx_str}"
    );

    let count_out = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "api",
            "--id",
            &run_id,
            "--grep",
            "repeated-remote-line",
            "--count",
        ],
        0,
    );
    assert_eq!(count_out["counts"][0]["count"], 2);

    let tiny_bytes = cli_json(
        &repo,
        &state,
        &["logs", "api", "--id", &run_id, "--max-bytes", "160"],
        0,
    );
    assert_eq!(tiny_bytes["truncated"], true);

    let plain_out = state_command(&state)
        .current_dir(&repo)
        .args(["logs", "api", "--id", &run_id, "--plain"])
        .output()
        .unwrap();
    assert_eq!(plain_out.status.code(), Some(0));
    let plain_str = String::from_utf8_lossy(&plain_out.stdout);
    assert_eq!(
        plain_str.matches("repeated-remote-line").count(),
        2,
        "{plain_str}"
    );
    assert!(!plain_str.contains(secret), "{plain_str}");

    cli_json(&repo, &state, &["stop", "--all"], 0);
}

#[cfg(unix)]
#[test]
fn on_demand_remote_logs_offline_select_without_daemon() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();

    fs::write(repo.join(".env.remote"), "REMOTE_KEY=offline-secret-777\n").unwrap();
    write_executable_script(
        &repo.join("fetch-logs"),
        r#"#!/bin/sh
echo "offline ok since=$RUNTREE_LOGS_SINCE explicit=${RUNTREE_LOGS_SINCE_EXPLICIT:-0} secret=$REMOTE_KEY"
"#,
    );
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: remote-offline
routing:
  enabled: false
services:
  api:
    environments:
      remote:
        url: "https://api.example.test"
        envFiles:
          - path: .env.remote
            secret: true
        logs: ./fetch-logs
"#,
    )
    .unwrap();

    // No daemon started: offline `--select` succeeds and redacts secrets.
    let pull = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "api",
            "--select",
            "api=remote",
            "--since",
            "1m",
            "--compact",
        ],
        0,
    );
    assert_eq!(pull["ok"], true);
    assert_eq!(pull["source"], "on-demand");
    let text = pull.to_string();
    assert!(text.contains("offline ok since=1m explicit=1"), "{text}");
    assert!(!text.contains("offline-secret-777"), "{text}");
    assert!(text.contains("***REDACTED***"), "{text}");

    // `logs --summary` without a daemon still returns `DAEMON_NOT_RUNNING`.
    let summary_err = cli_json(&repo, &state, &["logs", "--summary"], 3);
    assert_eq!(summary_err["error"]["code"], "DAEMON_NOT_RUNNING");
}

#[cfg(unix)]
#[test]
fn on_demand_remote_logs_stream_ndjson_and_killpg_orphan_reaping() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    let pid_file = tmp.path().join("descendant.pid");

    write_executable_script(
        &repo.join("tail-logs"),
        &format!(
            r#"#!/bin/sh
sleep 30 &
echo $! > "{}"
i=1
while true; do
  echo "stream-event-$i mode=$RUNTREE_LOGS_MODE"
  i=$((i + 1))
  sleep 0.05
done
"#,
            pid_file.display()
        ),
    );
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: remote-stream
routing:
  enabled: false
services:
  api:
    environments:
      remote:
        url: "https://api.example.test"
        logs:
          stream: ./tail-logs
"#,
    )
    .unwrap();

    let mut child = ChildGuard::new(
        state_command(&state)
            .current_dir(&repo)
            .args(["--json", "logs", "api", "--select", "api=remote", "-f"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );

    let stdout = child.0.as_mut().unwrap().stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut first_line = String::new();
    let mut second_line = String::new();
    reader.read_line(&mut first_line).unwrap();
    reader.read_line(&mut second_line).unwrap();

    let meta: Value = serde_json::from_str(first_line.trim()).unwrap();
    assert_eq!(meta["kind"], "meta");
    assert_eq!(meta["source"], "on-demand");
    let ev: Value = serde_json::from_str(second_line.trim()).unwrap();
    assert_eq!(ev["service"], "api");
    assert!(
        ev["text"]
            .as_str()
            .unwrap()
            .contains("stream-event-1 mode=stream"),
        "{ev}"
    );

    // Read descendant PID written by `./tail-logs`, then close stdout pipe to trigger BrokenPipe + killpg.
    let child_pid: i32 = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    drop(reader);

    let status = child.take().wait().unwrap();
    assert!(
        status.success(),
        "expected clean BrokenPipe exit, got {status:?}"
    );

    // Verify the spawned descendant `sleep 30` was reaped via killpg (zero orphan processes).
    let mut reaped = false;
    for _ in 0..30 {
        let alive = Command::new("kill")
            .args(["-0", &child_pid.to_string()])
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !alive {
            reaped = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(
        reaped,
        "descendant PID {child_pid} survived after remote stream closed"
    );
}

#[cfg(unix)]
#[test]
fn on_demand_remote_logs_failure_isolation_timeout_and_redacted_errors() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    let _guard = DaemonGuard::for_state_dir(&state);
    let slow_pid_file = tmp.path().join("slow-descendant.pid");

    fs::write(repo.join(".env.secret"), "API_TOKEN=super-secret-err-888\n").unwrap();
    write_executable_script(
        &repo.join("fail-logs"),
        r#"#!/bin/sh
echo "auth rejected for token=super-secret-err-888" >&2
exit 1
"#,
    );
    write_executable_script(
        &repo.join("slow-logs"),
        &format!(
            r#"#!/bin/sh
sleep 30 &
echo $! > "{}"
echo "still waiting with super-secret-err-888" >&2
sleep 30
"#,
            slow_pid_file.display()
        ),
    );
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: remote-errors
routing:
  enabled: false
services:
  web:
    environments:
      local:
        command: "sh -c 'echo web-healthy; sleep 60'"
  failapi:
    environments:
      remote:
        url: "https://fail.example.test"
        envFiles:
          - path: .env.secret
            secret: true
        logs:
          command: ./fail-logs
          hint: "Re-authenticate and retry."
  slowapi:
    environments:
      remote:
        url: "https://slow.example.test"
        envFiles:
          - path: .env.secret
            secret: true
        logs:
          command: ./slow-logs
          timeout: 600ms
          hint: "Narrow --since or raise logs.timeout."
"#,
    )
    .unwrap();

    let started = cli_json(
        &repo,
        &state,
        &[
            "start",
            "web=local",
            "failapi=remote",
            "slowapi=remote",
            "--compact",
        ],
        0,
    );
    let run_id = started["id"].as_str().unwrap().to_string();

    // 1. Failing `logs.command` returns LOG_COMMAND_FAILED (ExitCode::ServiceExited = 7),
    //    redacts secret in `details.output`, surfaces configured `hint`, and keeps active stack healthy.
    let fail = cli_json(&repo, &state, &["logs", "failapi", "--id", &run_id], 7);
    assert_eq!(fail["ok"], false);
    assert_eq!(fail["error"]["code"], "LOG_COMMAND_FAILED");
    assert_eq!(fail["error"]["details"]["exitCode"], 1);
    assert_eq!(fail["error"]["hint"], "Re-authenticate and retry.");
    let fail_output = fail["error"]["details"]["output"].as_str().unwrap();
    assert!(!fail_output.contains("super-secret-err-888"), "{fail}");
    assert!(fail_output.contains("***REDACTED***"), "{fail}");

    let status = cli_json(&repo, &state, &["status", "--active", "--compact"], 0);
    assert_eq!(status["activeDeploymentCount"], 1);
    assert_eq!(
        status["deployments"][0]["services"]["web"]["state"],
        "running"
    );

    // 2. Timed-out `logs.command` returns LOG_COMMAND_TIMEOUT (ExitCode::ReadyTimeout = 6) and reaps PGID.
    let timed = cli_json(&repo, &state, &["logs", "slowapi", "--id", &run_id], 6);
    assert_eq!(timed["ok"], false);
    assert_eq!(timed["error"]["code"], "LOG_COMMAND_TIMEOUT");
    assert_eq!(timed["error"]["details"]["timeoutMs"], 600);
    assert_eq!(
        timed["error"]["hint"],
        "Narrow --since or raise logs.timeout."
    );
    assert!(
        !timed.to_string().contains("super-secret-err-888"),
        "{timed}"
    );

    let pid_str = fs::read_to_string(&slow_pid_file)
        .expect("slow-logs script should have written descendant PID before timing out");
    let pid: i32 = pid_str.trim().parse().expect("valid descendant PID");
    let mut reaped = false;
    for _ in 0..30 {
        let alive = Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !alive {
            reaped = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(reaped, "timed-out descendant PID {pid} survived");

    cli_json(&repo, &state, &["stop", "--all"], 0);
}

#[cfg(unix)]
#[test]
fn on_demand_remote_logs_summary_all_purity_and_flag_mode_guards() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    let _guard = DaemonGuard::for_state_dir(&state);
    let marker = tmp.path().join("ran-remote.marker");

    write_executable_script(
        &repo.join("fetch-logs"),
        &format!(
            r#"#!/bin/sh
touch "{}"
echo "fetched-ok"
"#,
            marker.display()
        ),
    );
    write_executable_script(&repo.join("tail-logs"), "#!/bin/sh\necho stream-ok\n");
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: remote-guards
routing:
  enabled: false
services:
  web:
    environments:
      local:
        command: "sh -c 'echo web-line; sleep 60'"
  pullonly:
    environments:
      remote:
        url: "https://pull.example.test"
        logs:
          command: ./fetch-logs
  streamonly:
    environments:
      remote:
        url: "https://stream.example.test"
        logs:
          stream: ./tail-logs
  both:
    environments:
      remote:
        url: "https://both.example.test"
        logs:
          command: ./fetch-logs
          stream: ./tail-logs
  nologs:
    environments:
      remote:
        url: "https://nologs.example.test"
"#,
    )
    .unwrap();

    let started = cli_json(
        &repo,
        &state,
        &[
            "start",
            "web=local",
            "pullonly=remote",
            "streamonly=remote",
            "both=remote",
            "nologs=remote",
            "--compact",
        ],
        0,
    );
    let run_id = started["id"].as_str().unwrap().to_string();

    // 1. `logs --summary` exposes `onDemandLogs` capabilities and NEVER runs `logs.command`.
    let summary = cli_json(&repo, &state, &["logs", "--summary", "--id", &run_id], 0);
    let svcs = summary["services"].as_array().unwrap();
    let both_row = svcs.iter().find(|s| s["service"] == "both").unwrap();
    assert_eq!(both_row["state"], "configured");
    assert_eq!(
        both_row["onDemandLogs"],
        serde_json::json!({"pull": true, "stream": true})
    );
    let pull_row = svcs.iter().find(|s| s["service"] == "pullonly").unwrap();
    assert_eq!(
        pull_row["onDemandLogs"],
        serde_json::json!({"pull": true, "stream": false})
    );
    assert!(
        !marker.exists(),
        "`logs --summary` must never run logs.command"
    );

    // Text summary renders clean on-demand notation without local ring counters.
    let summary_text = state_command(&state)
        .current_dir(&repo)
        .args(["--text", "logs", "--summary", "--id", &run_id])
        .output()
        .unwrap();
    assert_eq!(summary_text.status.code(), Some(0));
    let summary_str = String::from_utf8_lossy(&summary_text.stdout);
    assert!(
        summary_str.contains("both  state=configured  logs=on-demand (pull,stream)"),
        "{summary_str}"
    );

    // 2. `logs --all` and implicit `logs` NEVER run `logs.command`.
    let _ = cli_json(&repo, &state, &["logs", "--all", "--id", &run_id], 0);
    let _ = cli_json(&repo, &state, &["logs", "--id", &run_id], 0);
    assert!(
        !marker.exists(),
        "`logs --all` / bare `logs` must never run logs.command"
    );

    // 3. Ring-only flags fail with `INVALID_ARGS` and `unsupportedFlags`.
    let ring_err = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "both",
            "--id",
            &run_id,
            "--after",
            "1",
            "--since-mark",
            "m",
            "--between",
            "1..2",
        ],
        2,
    );
    assert_eq!(ring_err["error"]["code"], "INVALID_ARGS");
    let unsupported = ring_err["error"]["details"]["unsupportedFlags"]
        .as_array()
        .unwrap();
    assert!(unsupported.contains(&serde_json::json!("--after")));
    assert!(unsupported.contains(&serde_json::json!("--since-mark")));
    assert!(unsupported.contains(&serde_json::json!("--between")));
    assert!(!marker.exists());

    // 4. Mode mismatches fail with `UNSUPPORTED_LOG_MODE` (ExitCode::InvalidArgs = 2).
    let no_stream = cli_json(
        &repo,
        &state,
        &["logs", "pullonly", "--id", &run_id, "-f"],
        2,
    );
    assert_eq!(no_stream["error"]["code"], "UNSUPPORTED_LOG_MODE");
    let no_pull = cli_json(&repo, &state, &["logs", "streamonly", "--id", &run_id], 2);
    assert_eq!(no_pull["error"]["code"], "UNSUPPORTED_LOG_MODE");

    // 5. `url:` service without `logs:` fails with `LOGS_NOT_CONFIGURED` (ExitCode::NotFound = 3).
    let not_cfg = cli_json(&repo, &state, &["logs", "nologs", "--id", &run_id], 3);
    assert_eq!(not_cfg["error"]["code"], "LOGS_NOT_CONFIGURED");

    // 6. Mixing managed and on-demand `url:` services fails with `INVALID_ARGS` (2).
    let mixed = cli_json(&repo, &state, &["logs", "web", "both", "--id", &run_id], 2);
    assert_eq!(mixed["error"]["code"], "INVALID_ARGS");
    assert!(!marker.exists());

    // 7. Managed ring `-f --request-id` still fails cleanly with `INVALID_ARGS`, and `docs --schema logs` resolves `ServiceLogsConfig`.
    let managed_follow_rid = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "web",
            "--id",
            &run_id,
            "-f",
            "--request-id",
            "rt_123",
        ],
        2,
    );
    assert_eq!(managed_follow_rid["error"]["code"], "INVALID_ARGS");
    let schema_alias = cli_json(&repo, &state, &["docs", "--schema", "logs"], 0);
    assert_eq!(schema_alias["definition"], "ServiceLogsConfig");

    cli_json(&repo, &state, &["stop", "--all"], 0);
}

#[cfg(unix)]
#[test]
fn review_remediation_remote_logs_traffic_plain_and_dry_run_regressions() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    let _guard = DaemonGuard::for_state_dir(&state);

    fs::write(
        repo.join(".env.secret"),
        "ANSI_SECRET=super-secret-ansi-99\nPORT=s3cr\n",
    )
    .unwrap();
    write_executable_script(
        &repo.join("ansi-fail-logs"),
        "#!/bin/sh\nprintf '\\033[31msuper-sec\\033[0mret-ansi-99\\n' >&2\nexit 1\n",
    );
    write_executable_script(
        &repo.join("partial-fail-stream"),
        "#!/bin/sh\necho dup-live\necho dup-live\necho 'stream err super-secret-ansi-99' >&2\nexit 9\n",
    );
    write_executable_script(
        &repo.join("big-pull"),
        "#!/bin/sh\ni=1\nwhile [ $i -le 30 ]; do\n  echo \"row-$i payload-$(printf '%0*d' 120 0)\"\n  i=$((i + 1))\ndone\n",
    );
    write_executable_script(
        &repo.join("dup-pull"),
        "#!/bin/sh\necho same-line\necho same-line\necho same-line\necho tail-line\n",
    );
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: remediation-cli
routing:
  mode: direct
  host: 127.0.0.1
services:
  web:
    environments:
      local:
        command: "sh -c 'echo web-ok; sleep 60'"
        route: true
        envFiles:
          - path: .env.secret
            secret: true
  ansifail:
    environments:
      remote:
        url: "https://ansi.example.test"
        envFiles:
          - path: .env.secret
            secret: true
        logs:
          command: ./ansi-fail-logs
          stream: ./partial-fail-stream
  bigpull:
    environments:
      remote:
        url: "https://big.example.test"
        logs:
          command: ./big-pull
  duppull:
    environments:
      remote:
        url: "https://dup.example.test"
        logs:
          command: ./dup-pull
"#,
    )
    .unwrap();

    // 1. `runtree traffic` with no daemon running on a config without `defaultPreset`
    //    returns `DAEMON_NOT_RUNNING` (exit 3), not `SELECTION_REQUIRED` (exit 2).
    let no_daemon_traffic = cli_json(&repo, &state, &["traffic"], 3);
    assert_eq!(no_daemon_traffic["error"]["code"], "DAEMON_NOT_RUNNING");

    // 2. ANSI-split secret in failing `logs.command` stderr is redacted in `details.output`.
    let ansi_err = cli_json(
        &repo,
        &state,
        &["logs", "ansifail", "--select", "ansifail=remote"],
        7,
    );
    assert_eq!(ansi_err["error"]["code"], "LOG_COMMAND_FAILED");
    let err_out = ansi_err["error"]["details"]["output"].as_str().unwrap();
    assert!(!err_out.contains("super-secret-ansi-99"), "{ansi_err}");
    assert!(err_out.contains("***REDACTED***"), "{ansi_err}");

    // 3. `logs.stream` (`-f`) exiting non-zero AFTER partial output returns ExitCode::ServiceExited (7),
    //    preserves consecutive duplicate lines in live NDJSON, and redacts stderr diagnostic.
    let partial_out = state_command(&state)
        .current_dir(&repo)
        .args([
            "--json",
            "logs",
            "ansifail",
            "--select",
            "ansifail=remote",
            "-f",
        ])
        .output()
        .unwrap();
    assert_eq!(
        partial_out.status.code(),
        Some(7),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&partial_out.stdout),
        String::from_utf8_lossy(&partial_out.stderr)
    );
    let ndjson_lines: Vec<Value> = String::from_utf8_lossy(&partial_out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).expect("valid NDJSON line"))
        .collect();
    let dup_count = ndjson_lines
        .iter()
        .filter(|v| v["text"].as_str() == Some("dup-live"))
        .count();
    assert_eq!(
        dup_count, 2,
        "live -f must not drop consecutive duplicates: {ndjson_lines:?}"
    );
    let stderr_str = String::from_utf8_lossy(&partial_out.stderr);
    assert!(!stderr_str.contains("super-secret-ansi-99"), "{stderr_str}");
    assert!(stderr_str.contains("***REDACTED***"), "{stderr_str}");

    // 4. Truncated on-demand remote pull never emits a `--between` hint (JSON or text).
    let trunc_json = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "bigpull",
            "--select",
            "bigpull=remote",
            "--max-bytes",
            "500",
        ],
        0,
    );
    assert_eq!(trunc_json["truncated"], true);
    let json_hint = trunc_json["hint"].as_str().unwrap_or("");
    assert!(!json_hint.contains("--between"), "{trunc_json}");
    let trunc_text = state_command(&state)
        .current_dir(&repo)
        .args([
            "--text",
            "logs",
            "bigpull",
            "--select",
            "bigpull=remote",
            "--max-bytes",
            "500",
        ])
        .output()
        .unwrap();
    assert_eq!(trunc_text.status.code(), Some(0));
    let trunc_text_str = String::from_utf8_lossy(&trunc_text.stdout);
    assert!(!trunc_text_str.contains("--between"), "{trunc_text_str}");

    // 5. `--plain --collapse` collapses consecutive duplicates instead of re-expanding `repeat`.
    let plain_collapsed = state_command(&state)
        .current_dir(&repo)
        .args([
            "logs",
            "duppull",
            "--select",
            "duppull=remote",
            "--plain",
            "--collapse",
        ])
        .output()
        .unwrap();
    assert_eq!(plain_collapsed.status.code(), Some(0));
    let stdout_owned = String::from_utf8_lossy(&plain_collapsed.stdout).into_owned();
    let collapsed_lines: Vec<&str> = stdout_owned.lines().collect();
    assert_eq!(collapsed_lines, vec!["same-line", "tail-line"]);

    // 6. `logs <svc> --all` fails argument validation (conflicts_with).
    let conflict = state_command(&state)
        .current_dir(&repo)
        .args(["logs", "web", "--all"])
        .output()
        .unwrap();
    assert_eq!(conflict.status.code(), Some(2));

    // 7. Text `start --dry-run` redacts short tainted secret in `launch override` (`PORT=s3cr`) just like JSON.
    let dry_text = state_command(&state)
        .current_dir(&repo)
        .args(["--text", "start", "web=local", "--dry-run"])
        .output()
        .unwrap();
    assert_eq!(dry_text.status.code(), Some(0));
    let dry_str = String::from_utf8_lossy(&dry_text.stdout);
    assert!(
        dry_str.contains("launch override: PORT=***REDACTED*** (configured)"),
        "expected redacted launch override in dry-run text: {dry_str}"
    );
    assert!(
        !dry_str.contains("s3cr"),
        "short secret leaked in dry-run text: {dry_str}"
    );
}
