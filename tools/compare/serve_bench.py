# serve_bench.py SCALE: the Go client's server against legato serve, on the
# demo with SINISTRES repeated SCALE times: the flow read cold, cached and
# refreshed, the column index, and the memory. Needs the demo (setup.sh),
# a release build, and the Go client built from the go tag:
#   git worktree add ../dku-go go && (cd ../dku-go && go build -o $W/dku ./cmd/dku)
import json, os, re, signal, subprocess, sys, time, urllib.request, statistics
R = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))
W = os.environ.get('W', os.path.join(R, 'target', 'compare'))
T = os.path.join(W, 'bench')
os.makedirs(T, exist_ok=True)
DEMO = os.path.join(W, 'demo')
GO = os.path.join(W, 'dku')
RS = os.path.join(R, 'target', 'release', 'legato')

def wait_http(url, n=100):
    for _ in range(n):
        try:
            return urllib.request.urlopen(url, timeout=2).read().decode()
        except Exception:
            time.sleep(0.1)
    raise SystemExit('no answer from ' + url)

def get(url, token, header):
    t = time.perf_counter()
    req = urllib.request.Request(url, headers={header: token})
    body = urllib.request.urlopen(req, timeout=300).read()
    return time.perf_counter() - t, body

def rss_kb(pid):
    out = subprocess.run(['ps', '-o', 'rss=', '-p', str(pid)], capture_output=True, text=True).stdout.strip()
    return int(out or 0)

def run(name, cmd, env, port, header, tokvar):
    log = open(f'{T}/{name}.log', 'w')
    p = subprocess.Popen(['/usr/bin/time', '-l'] + cmd, env=env, stdout=log, stderr=subprocess.STDOUT)
    page = wait_http(f'http://127.0.0.1:{port}/')
    token = re.search(tokvar + r' = "([0-9a-f]+)"', page).group(1)
    base = f'http://127.0.0.1:{port}'
    res = {}
    res['flow_cold'], body = get(f'{base}/api/flow?project=SINISTRES', token, header)
    res['nodes'] = len(json.loads(body)['nodes'])
    res['flow_cached'] = statistics.median(get(f'{base}/api/flow?project=SINISTRES', token, header)[0] for _ in range(5))
    res['flow_refresh'] = statistics.median(get(f'{base}/api/flow?project=SINISTRES&refresh=1', token, header)[0] for _ in range(5))
    res['columns'] = get(f'{base}/api/columns?project=SINISTRES', token, header)[0]
    time.sleep(1)
    res['rss_mb'] = rss_kb(p.pid) // 1024  # /usr/bin/time's own is tiny: its child's
    kids = subprocess.run(['pgrep', '-P', str(p.pid)], capture_output=True, text=True).stdout.split()
    if kids:
        res['rss_mb'] = rss_kb(kids[0]) // 1024
        os.kill(int(kids[0]), signal.SIGTERM)
    p.wait(timeout=30)
    log.close()
    m = re.search(r'(\d+)\s+maximum resident set size', open(f'{T}/{name}.log').read())
    res['peak_mb'] = int(m.group(1)) // (1024 * 1024) if m else None
    return res

scale = int(sys.argv[1])
demo = subprocess.Popen([DEMO, '-port', '7810', '-scale', str(scale)], stdout=open(f'{T}/demo.log', 'w'), stderr=subprocess.STDOUT)
try:
    time.sleep(2)
    line = [l for l in open(f'{T}/demo.log') if l.startswith('DSS dev=')][0]
    dev = re.search(r'dev=(\S+)', line).group(1)
    out = {'scale': scale}
    for name, binary, port, envp, header, tokvar in [
        ('go', GO, 7811, 'DKU', 'X-DKU-Token', 'window.DKU_TOKEN'),
        ('rust', RS, 7812, 'LEGATO', 'X-Legato-Token', 'window.LEGATO_TOKEN'),
    ]:
        cfg = f'{T}/cfg-{name}'
        os.makedirs(cfg, exist_ok=True)
        json.dump({'defaultInstance': 'dev', 'instances': [{'name': 'dev', 'url': dev, 'role': 'design'}]}, open(f'{cfg}/config.json', 'w'))
        env = dict(os.environ, HOME=T, **{f'{envp}_CONFIG_DIR': cfg, f'{envp}_DEV_API_KEY': 'demo'})
        out[name] = run(name, [binary, 'serve', '-port', str(port)], env, port, header, tokvar)
    print(json.dumps(out))
finally:
    demo.terminate()
