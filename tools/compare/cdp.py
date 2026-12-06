"""Drives the web page in headless Chrome over the DevTools protocol, for
comparing it with the native window: evaluate JS, wait, screenshot.

  python3 cdp.py URL OUT.png [JS-to-run-before-shot ...]
Each JS argument is evaluated in turn (awaiting promises), 600 ms apart, and
its result printed. The shot is taken last.
"""
import base64, json, os, socket, struct, subprocess, sys, time, urllib.request

# SIZE=1400x700 for a short window; the native one takes LEGATO_SNAPSHOT_SIZE.
VW, VH = (int(v) for v in os.environ.get("SIZE", "1400x900").split("x"))

# google-chrome on Linux, the application bundle on macOS.
CHROME = os.environ.get("CHROME") or ("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" if sys.platform == "darwin" else "google-chrome")

S = os.environ.get("W") or os.path.dirname(os.path.abspath(__file__))
PORT = int(os.environ.get("CDP_PORT") or 9333)


class WS:
    def __init__(self, url):
        host, rest = url[len("ws://"):].split("/", 1)
        h, p = host.split(":")
        self.s = socket.create_connection((h, int(p)))
        key = base64.b64encode(os.urandom(16)).decode()
        self.s.send((f"GET /{rest} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                     f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n").encode())
        buf = b""
        while b"\r\n\r\n" not in buf:
            buf += self.s.recv(4096)
        self.rest = buf.split(b"\r\n\r\n", 1)[1]
        self.n = 0

    def send(self, obj):
        data = json.dumps(obj).encode()
        hdr = bytes([0x81])
        n = len(data)
        if n < 126:
            hdr += bytes([0x80 | n])
        elif n < 65536:
            hdr += bytes([0x80 | 126]) + struct.pack(">H", n)
        else:
            hdr += bytes([0x80 | 127]) + struct.pack(">Q", n)
        mask = os.urandom(4)
        self.s.send(hdr + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))

    def _read(self, n):
        while len(self.rest) < n:
            self.rest += self.s.recv(1 << 20)
        out, self.rest = self.rest[:n], self.rest[n:]
        return out

    def recv(self):
        msg = b""
        while True:
            b0, b1 = self._read(2)
            n = b1 & 0x7F
            if n == 126:
                n = struct.unpack(">H", self._read(2))[0]
            elif n == 127:
                n = struct.unpack(">Q", self._read(8))[0]
            msg += self._read(n)
            if b0 & 0x80:
                return json.loads(msg)

    def call(self, method, **params):
        self.n += 1
        self.send({"id": self.n, "method": method, "params": params})
        while True:
            r = self.recv()
            if r.get("id") == self.n:
                return r.get("result", r)


def main():
    url, out, scripts = sys.argv[1], sys.argv[2], sys.argv[3:]
    chrome = subprocess.Popen([CHROME, "--headless=new", "--no-sandbox", "--disable-gpu", "--hide-scrollbars",
                               f"--user-data-dir={S}/chrome-cdp", f"--remote-debugging-port={PORT}", f"--window-size={VW},{VH}", "about:blank"],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for _ in range(50):
            try:
                tabs = json.load(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/json"))
                page = next(t for t in tabs if t["type"] == "page")
                break
            except Exception:
                time.sleep(0.2)
        ws = WS(page["webSocketDebuggerUrl"])
        ws.call("Emulation.setDeviceMetricsOverride", width=VW, height=VH, deviceScaleFactor=1, mobile=False)
        ws.call("Page.enable")
        ws.call("Page.navigate", url=url)
        time.sleep(4)
        for js in scripts:
            r = ws.call("Runtime.evaluate", expression=js, awaitPromise=True, returnByValue=True)
            print(json.dumps(r.get("result", r).get("value", r))[:2000])
            time.sleep(0.6)
        shot = ws.call("Page.captureScreenshot", format="png")
        open(out, "wb").write(base64.b64decode(shot["data"]))
    finally:
        chrome.kill()


if __name__ == "__main__":
    main()
