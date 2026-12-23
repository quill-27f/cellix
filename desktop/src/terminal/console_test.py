# Runs the Vitrine console helper (console.py) alone, on a pty, against local
# servers on the loopback. No cargo, no real machine. Run: python3 -I console_test.py
import base64, json, os, pty, select, socket, struct, subprocess, sys, tempfile, threading, time, tty, unittest, zlib

HERE = os.path.dirname(os.path.abspath(__file__))

def b64(x):
    return base64.b64encode(x if isinstance(x, bytes) else json.dumps(x).encode())

class Console:
    def __init__(self, helper=True):
        d = tempfile.mkdtemp()
        self.fake = os.path.join(d, "cellix")
        open(self.fake, "w").write("#!/bin/sh\necho 'attach --stdio'\n")
        os.chmod(self.fake, 0o755)
        self.pid, self.fd = pty.fork()
        if not self.pid:
            os.execvp(sys.executable, [sys.executable, "-Ic", open(os.path.join(HERE, "console.py")).read(), "chal", self.fake])
        tty.setraw(self.fd)
        self.buf = b""
        self.lines = {}
        self.greeting = self.until(lambda: b"\x1b\\" in self.buf, 30)
        if helper:
            # What Desktop does after the greeting: send the helper proper over the console.
            self.say(b"0:L" + b64(zlib.compress(open(os.path.join(HERE, "console_main.py"), "rb").read())))

    def pump(self, wait=0.05):
        r, _, _ = select.select([self.fd], [], [], wait)
        if r:
            try:
                self.buf += os.read(self.fd, 65536)
            except OSError:
                return False
        return True

    def until(self, cond, secs):
        end = time.time() + secs
        look = 0
        while time.time() < end:
            self.pump()
            # A condition may decode all that came so far, and a PTY gives a KB at a time: looked
            # at after each read, a 2 MB transfer took the test's whole limit by itself.
            began = time.time()
            if began >= look:
                if cond():
                    return self.buf
                look = time.time() + max(0.05, 4 * (time.time() - began))
        raise AssertionError("timeout; saw %r" % self.buf[-200:])

    def say(self, line):
        # Never blocks for good: a helper that stops reading fails the test.
        data = b"#" + line + b"\n"
        end = time.time() + 30
        while data:
            _, w, _ = select.select([], [self.fd], [], 0.1)
            if w:
                data = data[os.write(self.fd, data):]
            else:
                self.pump(0)
            if time.time() > end:
                raise AssertionError("the helper stopped reading")

    def frames(self, key):
        """Everything the helper said on `key` so far: (data bytes, [control words])."""
        data, words = b"", []
        text = self.buf.split(b"\x1b\\", 1)[-1]
        for line in text.split(b"\n"):
            if line.startswith(key + b":"):
                rest = line[len(key) + 1:]
                if rest.startswith(b"!") or rest == b".":
                    words.append(rest)
                else:
                    try:
                        data += base64.b64decode(rest)
                    except Exception:
                        pass
        return data, words

    def wait_words(self, key, word, secs=30):
        self.until(lambda: word in self.frames(key)[1], secs)

    def ended_alone(self, secs=30):
        """True when the helper process ends by itself, having said its last word."""
        end = time.time() + secs
        while time.time() < end:
            self.pump()
            done, _ = os.waitpid(self.pid, os.WNOHANG)
            if done:
                self.pid = 0
                return True
        return False

    def close(self):
        if not self.pid:
            return
        try:
            self.say(b"0:q")
            os.close(self.fd)
        except OSError:
            pass
        subprocess.run(["kill", str(self.pid)], stderr=subprocess.DEVNULL)
        try:
            os.waitpid(self.pid, 0)
        except OSError:
            pass

def closed_port():
    """A port nothing listens on. Not a server() closed again: on Linux its thread, still in
    accept(), keeps the socket listening after close(), so a connection to it is taken."""
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
    s.close()
    return port

def server(family=socket.AF_INET, host="127.0.0.1", handler=None):
    s = socket.socket(family)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind((host, 0))
    s.listen(128)
    port = s.getsockname()[1]
    def run():
        while True:
            try:
                c, _ = s.accept()
            except OSError:
                return
            threading.Thread(target=handler, args=(c,), daemon=True).start()
    threading.Thread(target=run, daemon=True).start()
    return s, port

def echo(c):
    while True:
        d = c.recv(4096)
        if not d:
            break
        c.sendall(d)
    c.close()

def open_port(con, key, port):
    con.say(key + b":t" + b64({"port": port}))

def reply_then_close(size):
    def handler(c):
        # Waits for the request's end, answers, closes at once: the answer, its end and
        # the connection's close reach the helper together.
        while c.recv(4096):
            pass
        c.sendall(bytes(i % 251 for i in range(size)))
        c.close()
    return handler

class Tests(unittest.TestCase):
    def setUp(self):
        self.con = Console()
        self.addCleanup(self.con.close)

    def test_greeting_names_the_credit_version(self):
        self.assertIn(b"grid2;chal", self.con.greeting)

    def test_a_port_echoes_and_both_halves_close_cleanly(self):
        s, port = server(handler=echo)
        self.addCleanup(s.close)
        open_port(self.con, b"7", port)
        self.con.say(b"7:i" + b64(b"hello"))
        self.con.until(lambda: self.con.frames(b"7")[0] == b"hello", 30)
        self.con.say(b"7:e")
        self.con.wait_words(b"7", b".")
        self.assertNotIn(b"!lost", self.con.frames(b"7")[1])
        self.con.wait_words(b"7", b"!closed")

    def test_a_port_nothing_listens_on_is_refused(self):
        port = closed_port()
        open_port(self.con, b"7", port)
        self.con.wait_words(b"7", b"!refused")

    def test_only_a_real_port_number_opens(self):
        for bad in (0, 70000, "80", None, True):
            self.con.say(b"9:t" + b64({"port": bad}))
            self.con.wait_words(b"9", b"!bad")
            self.con.buf = self.con.buf.replace(b"9:!bad", b"")

    def test_a_server_on_ipv6_loopback_alone_is_found(self):
        s, port = server(socket.AF_INET6, "::1", echo)
        self.addCleanup(s.close)
        open_port(self.con, b"7", port)
        self.con.say(b"7:i" + b64(b"six"))
        self.con.until(lambda: self.con.frames(b"7")[0] == b"six", 30)

    def test_a_cut_off_transfer_is_lost_not_closed(self):
        def cut(c):
            c.sendall(b"x" * 1000)
            time.sleep(0.2)
            c.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
            c.close()
        s, port = server(handler=cut)
        self.addCleanup(s.close)
        open_port(self.con, b"7", port)
        self.con.wait_words(b"7", b"!lost")
        self.assertNotIn(b".", self.con.frames(b"7")[1])
        self.assertNotIn(b"!closed", self.con.frames(b"7")[1])

    def test_a_clean_end_from_the_server_is_a_close_not_a_loss(self):
        def done(c):
            c.sendall(b"all")
            c.close()
        s, port = server(handler=done)
        self.addCleanup(s.close)
        open_port(self.con, b"7", port)
        self.con.wait_words(b"7", b".")
        self.assertEqual(self.con.frames(b"7")[0], b"all")

    def test_no_more_than_the_credit_goes_out_until_more_is_given(self):
        total = 2 * 1024 * 1024
        def flood(c):
            try:
                c.sendall(b"y" * total)
            except OSError:
                pass
        s, port = server(handler=flood)
        self.addCleanup(s.close)
        open_port(self.con, b"7", port)
        self.con.until(lambda: len(self.con.frames(b"7")[0]) >= 262144, 20)
        for _ in range(40):
            self.con.pump(0.05)
        self.assertEqual(len(self.con.frames(b"7")[0]), 262144)
        self.con.say(b"7:a" + str(total).encode())
        self.con.until(lambda: len(self.con.frames(b"7")[0]) == total, 20)

    def test_sixty_connections_wait_their_turn_and_never_more_than_32_at_once(self):
        live, most, lock = [0], [0], threading.Lock()
        def hold(c):
            with lock:
                live[0] += 1
                most[0] = max(most[0], live[0])
            time.sleep(0.3)
            c.sendall(b"ok")
            c.close()
            with lock:
                live[0] -= 1
        s, port = server(handler=hold)
        self.addCleanup(s.close)
        for n in range(60):
            open_port(self.con, b"%d" % (10 + n), port)
        for n in range(60):
            key = b"%d" % (10 + n)
            self.con.until(lambda key=key: self.con.frames(key)[0] == b"ok" and b"." in self.con.frames(key)[1], 30)
            self.con.say(key + b":e")
        self.assertLessEqual(most[0], 32)
        self.assertGreater(most[0], 1)

    def test_input_sent_while_a_connection_waits_is_kept(self):
        def hold(c):
            time.sleep(0.5)
            echo(c)
        s, port = server(handler=hold)
        self.addCleanup(s.close)
        for n in range(33):
            open_port(self.con, b"%d" % (10 + n), port)
        self.con.say(b"42:i" + b64(b"late"))
        time.sleep(0.7)
        for n in range(32):
            self.con.say(b"%d:x" % (10 + n))  # Frees the slots; 42 is then let in.
        self.con.until(lambda: self.con.frames(b"42")[0] == b"late", 10)

    def test_closing_a_channel_ends_its_socket(self):
        ended = threading.Event()
        def watch(c):
            while c.recv(100):
                pass
            ended.set()
        s, port = server(handler=watch)
        self.addCleanup(s.close)
        open_port(self.con, b"7", port)
        time.sleep(0.3)
        self.con.say(b"7:x")
        self.assertTrue(ended.wait(5))

    def test_the_helper_leaving_ends_its_sockets(self):
        ended = threading.Event()
        def watch(c):
            while c.recv(100):
                pass
            ended.set()
        s, port = server(handler=watch)
        self.addCleanup(s.close)
        open_port(self.con, b"7", port)
        time.sleep(0.3)
        self.con.say(b"0:q")
        self.assertTrue(ended.wait(5))

    def test_a_stalled_reader_does_not_stop_the_helper_hearing_us(self):
        def flood(c):
            try:
                c.sendall(b"z" * (8 * 1024 * 1024))
            except OSError:
                pass
        s, port = server(handler=flood)
        self.addCleanup(s.close)
        open_port(self.con, b"7", port)
        self.con.say(b"7:a4000000")
        time.sleep(1.5)  # We read nothing: the line is full and the helper must not block.
        self.con.say(b"0:p")
        self.con.until(lambda: b"0:p\n" in self.con.buf, 10)


class Admit(unittest.TestCase):
    """The helper's admission of waiting connections, run in this process with its connects
    counted: it is the helper's own code, with no console under it."""

    def helper(self):
        ns = {"__name__": "helper"}
        exec(open(os.path.join(HERE, "console_main.py")).read(), ns)
        return ns

    def full(self, ns, attempts, delay):
        """32 live connections and 32 waiting for a service that is down."""
        keep = []
        for i in range(32):
            a, b = socket.socketpair()
            keep.append((a, b))
            st = ns["Sock"](1)
            st.sock = a
            ns["socks"][b"l%d" % i] = st
        for i in range(32):
            ns["socks"][b"w%d" % i] = ns["Sock"](9)

        def connect(port, left=None):
            attempts.append(port)
            time.sleep(delay)
            return None

        ns["connect"] = connect
        return keep

    def test_a_freed_slot_tries_each_waiting_connection_once_and_not_again_for_each_refusal(self):
        ns, attempts = self.helper(), []
        keep = self.full(ns, attempts, 0)
        ns["sock_end"](b"l0", "closed")
        for _ in range(100):
            if not any(not s.live() for s in ns["socks"].values()):
                break
            ns["admit"]()
        self.assertEqual(len(attempts), 32, "one try for each that waited")
        self.assertFalse([k for k in ns["socks"] if k.startswith(b"w")])

    def opens(self, n):
        return b"".join(
            b"#o%d:t" % i + b64({"port": 9}) + b"\n" for i in range(n)
        )

    def test_a_read_of_many_opens_and_a_ping_answers_the_ping_at_once(self):
        ns, attempts = self.helper(), []
        ns["connect"] = lambda port, left=None: (attempts.append(port), time.sleep(0.2), None)[2]
        began = time.monotonic()
        rest = ns["feed"](self.opens(40) + b"#0:p\n")
        self.assertEqual(rest, b"")
        self.assertLess(time.monotonic() - began, 0.3, "opens only wait; none is tried while lines are read")
        self.assertIn(b"0:p\n", list(ns["lines"][0]))
        self.assertEqual(attempts, [])

    def test_a_quit_after_many_opens_is_read_before_any_open(self):
        ns, attempts = self.helper(), []
        ns["connect"] = lambda port, left=None: (attempts.append(port), time.sleep(0.2), None)[2]
        began = time.monotonic()
        self.assertIsNone(ns["feed"](self.opens(40) + b"#0:q\n"))
        self.assertLess(time.monotonic() - began, 0.3)
        self.assertEqual(attempts, [])
        self.assertEqual(len(ns["socks"]), 0, "nothing was opened for a console that is ending")

    def test_one_pass_has_one_budget_whatever_it_holds_and_closes_never_admit(self):
        ns, attempts = self.helper(), []
        keep = self.full(ns, attempts, 0.2)
        began = time.monotonic()
        for i in range(32):
            ns["sock_end"](b"l%d" % i, "closed")
        self.assertLess(time.monotonic() - began, 0.2, "a batch of closes admits nobody")
        self.assertEqual(attempts, [])
        began = time.monotonic()
        ns["admit"]()
        self.assertLess(time.monotonic() - began, 0.7, "one pass, one budget")
        self.assertLessEqual(len(attempts), 3)

    def test_a_quit_behind_forty_opens_and_many_reads_is_heard_before_any_connect(self):
        """The loop is driven with a stdin that is readable until its last chunk is taken, with
        no real pipe whose writer could leave a gap: the same on any machine, and past the 64
        reads of a turn."""
        ns, attempts = self.helper(), []
        ns["connect"] = lambda port, left=None: (attempts.append(port), time.sleep(0.2), None)[2]
        frame = b"#o%d:i" + base64.b64encode(b"x" * 12000) + b"\n"
        wire = self.opens(40) + b"".join(frame % (i % 40) for i in range(100)) + b"#0:q\n"
        chunks = [wire[i:i + 16384] for i in range(0, len(wire), 16384)]
        self.assertGreater(len(chunks), 70)
        real_os, real_select = ns["os"], ns["select"]

        class FakeOS:
            def __getattr__(self, name):
                return getattr(real_os, name)

            def read(self, fd, n):
                return chunks.pop(0) if fd == 0 else real_os.read(fd, n)

        class FakeSelect:
            def __getattr__(self, name):
                return getattr(real_select, name)

            def select(self, r, w, x, timeout=None):
                return ([0] if chunks and 0 in r else []), [], []

        ns["os"], ns["select"] = FakeOS(), FakeSelect()
        began = time.monotonic()
        ns["loop"](b"")
        self.assertLess(time.monotonic() - began, 2.0, "the quit stood behind connects")
        self.assertEqual(attempts, [], "no connect while anything was readable")
        self.assertEqual(chunks, [], "every chunk was read")

    def test_slow_connects_never_hold_the_input_loop_for_long(self):
        ns, attempts = self.helper(), []
        keep = self.full(ns, attempts, 0.05)
        began = time.monotonic()
        ns["sock_end"](b"l0", "closed")
        self.assertLess(time.monotonic() - began, 0.6, "a pass is bounded, the rest wait for the next")
        for _ in range(400):
            if not any(not s.live() for s in ns["socks"].values()):
                break
            began = time.monotonic()
            ns["admit"]()
            self.assertLess(time.monotonic() - began, 0.6)
        self.assertEqual(len(attempts), 32)


class Loader(unittest.TestCase):
    def test_a_module_that_does_not_load_ends_the_console_with_its_last_word(self):
        c = Console(helper=False)
        try:
            c.say(b"0:L" + b64(b"not zlib"))
            c.until(lambda: b"0:q\n" in c.buf, 30)
        finally:
            c.close()

    def test_anything_but_the_module_first_ends_the_console(self):
        c = Console(helper=False)
        try:
            c.say(b"0:p")
            c.until(lambda: b"0:q\n" in c.buf, 30)
        finally:
            c.close()

class Early(unittest.TestCase):
    def test_bytes_that_wait_for_a_socket_are_kept_to_a_total_bound(self):
        con = Console()
        self.addCleanup(con.close)
        s, port = server(handler=echo)
        self.addCleanup(s.close)
        # 32 sockets are live; the rest wait, with their first bytes kept.
        for i in range(100, 148):
            open_port(con, str(i).encode(), port)
        for i in range(132, 148):
            # As Desktop sends: lines of one chunk, each well under the helper's line limit.
            for _ in range(25):
                con.say(str(i).encode() + b":i" + b64(b"x" * 12000))
        con.until(lambda: any(b"!lost" in con.frames(str(i).encode())[1] for i in range(132, 148)), 30)

class Ordering(unittest.TestCase):
    def test_a_reply_is_whole_before_its_close_is_told(self):
        con = Console()
        self.addCleanup(con.close)
        size = 3_000_000
        s, port = server(handler=reply_then_close(size))
        self.addCleanup(s.close)
        open_port(con, b"7", port)
        con.say(b"7:i" + b64(b"GET /"))
        con.say(b"7:e")
        # A reader that grants credit as Desktop does, reading each line once.
        got, seen, closed_at = 0, len(con.buf), None
        end = time.time() + 60
        while time.time() < end and closed_at is None:
            con.pump(0.02)
            cut = con.buf.rfind(b"\n")
            if cut < seen:
                continue
            for line in con.buf[seen:cut].split(b"\n"):
                if not line.startswith(b"7:"):
                    continue
                rest = line[2:]
                if rest == b"!closed":
                    closed_at = got
                elif not rest.startswith(b"!") and rest != b".":
                    n = len(base64.b64decode(rest))
                    got += n
                    con.say(b"7:a" + str(n).encode())
            seen = cut + 1
        self.assertEqual(closed_at, size, "the close came before the whole reply")

    def test_the_first_open_that_arrives_with_the_loader_is_handled_at_once(self):
        con = Console(helper=False)
        self.addCleanup(con.close)
        port = closed_port()
        helper = b64(zlib.compress(open(os.path.join(HERE, "console_main.py"), "rb").read()))
        # One write holds the loader's frame and a whole open: nothing else follows.
        os.write(con.fd, b"#0:L" + helper + b"\n#7:t" + b64({"port": port}) + b"\n")
        con.wait_words(b"7", b"!refused", 10)

    def test_a_quit_ends_the_helper_by_itself_with_its_last_word_last(self):
        con = Console()
        self.addCleanup(con.close)
        s, port = server(handler=echo)
        self.addCleanup(s.close)
        open_port(con, b"7", port)
        con.say(b"7:i" + b64(b"x" * 20000))
        con.until(lambda: len(con.frames(b"7")[0]) > 1000, 30)
        con.say(b"0:q")
        self.assertTrue(con.ended_alone(), "the helper kept running after a quit")
        self.assertTrue(con.buf.endswith(b"0:q\n") or con.buf.rstrip().endswith(b"0:q"), con.buf[-80:])


if __name__ == "__main__":
    unittest.main()
