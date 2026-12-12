"""Exercise the actual Cellix desktop handshake and a held PTY over disposable SSH.

From the repo root, after harness/x build -p cellix:
    harness/guard.sh -- python3 -I desktop/tests/loopback.py --cycles 100

Requires Unix, OpenSSH client, sshd with unprivileged inetd support and a
non-root account. No system configuration changes, user keys or remote hosts.
Use --local for the same protocol checks on a direct PTY without SSH.

2026-12-12 on macOS 27.2.1 arm64, OpenSSH 10.5p1, the development build
reporting 0.33.4 passed 100 loopback interruptions with no failed reattachments.
All 101 observations came from shell PID 13993 and the original broker token.
Wrong-token and missing-broker attempts each exited 78. Elapsed time from
starting the replacement transport to the ready marker was 124 ms p50 and
145 ms p95. Unprivileged sshd reported macOS BSM audit permission warnings.
This measures the CLI protocol on localhost. GUI recovery, real network
latency, sleep, credentials and process leak profiling are separate checks.
"""

import argparse
from contextlib import contextmanager, ExitStack
import fcntl
import json
import os
from pathlib import Path
import pty
import pwd
import re
import select
import shlex
import shutil
import socket
import statistics
import struct
import subprocess as sp
import tempfile
import termios
import time
import tty

PREFIX = b'\x1b]777;cellix;1;'
MESSAGE = re.compile(re.escape(PREFIX) + rb'(ready;[0-9a-f]{32}|missing|mismatch)\x1b\\')
LOOPBACK = '127.0.0.1'


def stop(process):
    if process.poll() is None:
        process.kill()
    process.wait(timeout=5)


def ssh_setup(root, env, authorized):
    """The parent accepts one loopback connection for each sshd -i instance."""
    for name in ['host', 'client']:
        sp.run(['ssh-keygen', '-q', '-t', 'ed25519', '-N', '', '-f', root / name],
               check=True, env=env, timeout=10)
    # StrictModes checks every ancestor of the authorization file, including
    # a world-writable /tmp. Keep the public key in a private, owned tree.
    shutil.copyfile(root / 'client.pub', authorized)
    authorized.chmod(0o600)
    login = pwd.getpwuid(os.getuid()).pw_name
    config = root / 'server.conf'
    config.write_text(f"""HostKey {root}/host
AuthorizedKeysFile "{authorized}"
AllowUsers {login}
PasswordAuthentication no
KbdInteractiveAuthentication no
AuthenticationMethods publickey
PermitRootLogin no
PermitUserRC no
DisableForwarding yes
UsePAM no
UseDNS no
LogLevel ERROR
SetEnv ZDOTDIR={root} BASH_ENV=/dev/null
ForceCommand {root}/run
""")
    daemon = shutil.which('sshd', path=env['PATH'])
    if daemon is None:
        raise RuntimeError('sshd unavailable. Use --local for direct PTY checks.')
    sp.run([daemon, '-t', '-f', config], env=env, check=True, timeout=10)
    client = [
        'ssh', '-F', '/dev/null', '-tt', '-l', login, '-i', root / 'client',
        '-o', 'IdentitiesOnly=yes', '-o', 'IdentityAgent=none', '-o', 'BatchMode=yes',
        '-o', 'GlobalKnownHostsFile=/dev/null', '-o', f'UserKnownHostsFile={root}/known',
        '-o', 'StrictHostKeyChecking=yes', '-o', 'UpdateHostKeys=no',
        '-o', 'ConnectTimeout=5', '-o', 'ServerAliveInterval=15', '-o', 'ServerAliveCountMax=3',
    ]
    return [daemon, '-i', '-e', '-f', config], client


def controlling_tty():
    fcntl.ioctl(0, termios.TIOCSCTTY, 0)


@contextmanager
def connection(root, env, ssh, args):
    with ExitStack() as stack:
        master, slave = pty.openpty()
        terminal = stack.enter_context(os.fdopen(master, "rb", buffering=0))
        tty.setraw(slave)
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 36, 132, 0, 0))
        if ssh:
            daemon, client = ssh
            listener = stack.enter_context(socket.socket())
            listener.bind((LOOPBACK, 0))
            listener.listen(1)
            listener.settimeout(8)
            port = listener.getsockname()[1]
            key = (root / 'host.pub').read_text().strip()
            (root / 'known').write_text(f'[{LOOPBACK}]:{port} {key}\n')
            # Only the exact command below is ever run by the daemon. The
            # user's login shell receives no command from an untrusted source.
            (root / 'run').write_text('#!/bin/sh\ncd ' + str(root) + '\nexec ' +
                                      shlex.join(['/usr/bin/env', '-i', *[f'{k}={v}' for k, v in env.items()], *map(str, args)]) + '\n')
            (root / 'run').chmod(0o700)
            args = [*client, '-p', str(port), LOOPBACK, 'cellix-fixture']
        try:
            process = sp.Popen(args, env=env, cwd=root, stdin=slave, stdout=slave, stderr=slave,
                               start_new_session=True, preexec_fn=controlling_tty)
        finally:
            os.close(slave)
        stack.callback(stop, process)
        if ssh:
            channel, _ = listener.accept()
            listener.close()
            with channel:
                server = sp.Popen(daemon, env=env, cwd=root, stdin=channel, stdout=channel)
            stack.callback(stop, server)
        try:
            yield master, process
        finally:
            # Drop the transport rather than sending Quit to the workspace.
            if ssh:
                stop(process)
                server.wait(timeout=8)
            else:
                # Closing the PTY also unblocks pending display writes.
                terminal.close()
                process.wait(timeout=8)


def wait_for(fd, check):
    data = bytearray()
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        result = check(data)
        if result:
            return result
        if not select.select([fd], [], [], 0.05)[0]:
            continue
        try:
            chunk = os.read(fd, 65536)
        except OSError:
            break
        if not chunk:
            break
        tail = data[-6:] + chunk
        data.extend(chunk)
        if b'\x1b[6n' in tail:
            os.write(fd, b'\x1b[1;1R')
        if b'\x1b]11;?' in tail:
            os.write(fd, b'\x1b]11;rgb:1010/1111/1414\x1b\\\x1b[?62c')
    raise RuntimeError(f'No expected response. Last PTY bytes {bytes(data[-180:])!r}')


def reject(root, env, ssh, binary, project, identity, reason):
    args = [binary, '--desktop-attach', identity, 'dark', project]
    with connection(root, env, ssh, args) as (fd, process):
        failure = wait_for(fd, MESSAGE.search).group(1)
        if failure != reason or process.wait(timeout=8) != 78:
            raise RuntimeError(f'Expected {reason!r}, got {failure!r}')


def exercise(root, binary, local, cycles, authorized):
    env = dict(PATH='/usr/bin:/bin:/usr/sbin:/sbin', TERM='xterm-256color',
               HOME=str(root), SHELL='/bin/sh', TMPDIR=str(root),
               XDG_CACHE_HOME=str(root), LANG='en_US.UTF-8')
    help_text = sp.check_output([binary, '--help'], env=env, timeout=10)
    if b'--desktop-attach ' not in help_text:
        raise RuntimeError('Build a Cellix CLI with --desktop-attach support first.')
    ssh = None if local else ssh_setup(root, env, authorized)
    project = root / "Alice's project"
    project.mkdir()
    log = project / 'observations'
    identity = None
    shell_pid = None
    durations = []
    for cycle in range(cycles + 1):
        flags = ['--desktop-attach', identity] if identity else ['--desktop']
        started = time.monotonic()
        with connection(root, env, ssh, [binary, *flags, 'dark', project]) as (fd, _):
            message = wait_for(fd, MESSAGE.search).group(1).decode()
            if cycle == 0:
                if not message.startswith('ready;'):
                    raise RuntimeError(message)
                identity = message.split(';')[1]
                if identity == '0' * 32:
                    raise RuntimeError('Brokerless workspace')
                wrong = 'a' * 32 if identity != 'a' * 32 else 'b' * 32
                reject(root, env, ssh, binary, project, wrong, b'mismatch')
            else:
                if message != 'ready;' + identity:
                    raise RuntimeError(f'Wrong broker after cycle {cycle}')
                durations.append(time.monotonic() - started)
            # place_keys leaves a plain shell unfocused after a rejoin.
            # Ctrl+J focuses the existing shell. A replacement fails the PID check.
            os.write(fd, b'\n')
            os.write(fd, b'printf "%s\\n" "$$" >> observations\r')
            wait_for(fd, lambda _: log.exists() and log.read_bytes().count(b'\n') >= cycle + 1)
            records = log.read_text().splitlines()
            shell_pid = shell_pid or int(records[0])
            if records != [str(shell_pid)] * (cycle + 1):
                raise RuntimeError('Shell identity changed or command replayed')
            if cycle == cycles:
                os.write(fd, b'exit\r')
    missing = root / 'missing'
    missing.mkdir()
    reject(root, env, ssh, binary, missing, identity, b'missing')
    print(json.dumps(dict(transport='local PTY' if local else 'loopback OpenSSH',
                          recoveries=cycles, shell_pid=shell_pid, commands=len(records),
                          rejected=["mismatch", "missing"],
                          p50_transport_to_ready_ms=round(statistics.median(durations)*1000),
                          p95_transport_to_ready_ms=round(sorted(durations)[(95*cycles-1)//100]*1000))))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, default=Path('target/debug/cellix'))
    parser.add_argument('--local', action='store_true')
    parser.add_argument('--key-parent', type=Path, default=Path.home(),
                        help='Private parent directory for the temporary authorized public key')
    parser.add_argument('--cycles', type=int, default=1)
    options = parser.parse_args()
    if options.cycles < 1:
        parser.error('Need at least one interruption')
    if not options.local and os.getuid() == 0:
        parser.error('Run as an ordinary user')
    with ExitStack() as stack:
        tmp = stack.enter_context(tempfile.TemporaryDirectory(prefix='cxl', dir='/tmp'))
        authorized = None
        if not options.local:
            keys = stack.enter_context(tempfile.TemporaryDirectory(prefix='.cxl', dir=options.key_parent))
            authorized = Path(keys).resolve() / 'authorized'
        exercise(Path(tmp).resolve(), options.binary.resolve(), options.local, options.cycles, authorized)
