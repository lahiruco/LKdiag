#!/usr/bin/env python3
"""Build db/pid_catalogue.sqlite and manifest.json from source/ (standard library only).

  python3 tools/build_catalogue.py            rebuild in place
  python3 tools/build_catalogue.py --check    rebuild to a temporary file and compare with the shipped manifest

To update the data: replace or add files in source/, edit source/index.json, run this, then run the Rust tests.
Source files are never edited. Corrections belong in OVERRIDES below, with a reason and evidence.
"""
import collections, csv, hashlib, json, os, re, sqlite3, sys, tempfile
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SYMBOL = {'volts':'V','millivolts':'mV','amps':'A','milliamps':'mA','celsius':'°C','fahrenheit':'°F','percent':'%','degrees':'°','rpm':'rpm','kilometersPerHour':'km/h','milesPerHour':'mph','metersPerSecond':'m/s','milliseconds':'ms','seconds':'s','minutes':'min','hours':'h','days':'days','kilometers':'km','miles':'mi','meters':'m','centimeters':'cm','millimeters':'mm','feet':'ft','newtonMeters':'N·m','kilopascal':'kPa','bars':'bar','psi':'psi','liters':'L','gallons':'gal','ampereHours':'Ah','metersPerSecondSquared':'m/s²','kilowattHours':'kWh','wattHours':'Wh','kilowatts':'kW','watts':'W','gramsPerSecond':'g/s','gravity':'g','kilogramsPerHour':'kg/h','ohms':'Ω','milliohms':'mΩ','kiloohms':'kΩ','megaohms':'MΩ','milligramsPerStroke':'mg/stroke','hertz':'Hz','litersPerHour':'L/h','radians':'rad','gramsPerLiter':'g/L','kilowattHoursPer100Kilometers':'kWh/100 km','kilowattHoursPer100Miles':'kWh/100 mi','hex':'hex','pascal':'Pa','coulombs':'C','joules':'J'}
LABELS = {'offon':('off','on'),'onoff':('on','off'),'noyes':('no','yes'),'yesno':('yes','no')}
# unit -> (quantity, factor to base unit, offset)
BASE = {'celsius':('temperature',1,0),'fahrenheit':('temperature',5/9,-160/9),'kilopascal':('pressure',1,0),'bars':('pressure',100,0),'psi':('pressure',6.894757,0),'pascal':('pressure',.001,0),'volts':('voltage',1,0),'millivolts':('voltage',.001,0),'amps':('current',1,0),'milliamps':('current',.001,0),'kilometers':('length',1,0),'miles':('length',1.609344,0),'meters':('length',.001,0),'centimeters':('length',1e-5,0),'millimeters':('length',1e-6,0),'kilometersPerHour':('speed',1,0),'milesPerHour':('speed',1.609344,0),'metersPerSecond':('speed',3.6,0),'seconds':('time',1,0),'milliseconds':('time',.001,0),'minutes':('time',60,0),'hours':('time',3600,0),'kilowatts':('power',1,0),'watts':('power',.001,0),'kilowattHours':('energy',1,0),'wattHours':('energy',.001,0),'liters':('volume',1,0),'gallons':('volume',3.785412,0),'percent':('ratio',1,0),'rpm':('rotation',1,0),'newtonMeters':('torque',1,0),'degrees':('angle',1,0),'ampereHours':('charge',1,0),'ohms':('resistance',1,0),'milliohms':('resistance',.001,0),'kiloohms':('resistance',1e3,0),'gramsPerSecond':('mass flow',1,0),'kilogramsPerHour':('mass flow',1/3.6,0)}
# (service, identifier, unit, source add or None) -> corrected fields. Applied by the app, never written into `signal`.
OVERRIDES = [
  ('01','5D','degrees',dict(add_=-210,min_value=-210,max_value=301.992),'The source offset is -38665, which makes every value impossible.','SAE J1979 PID 5D is (256*A + B) / 128 - 210, and the source file itself declares the range -210 to 301.992.'),
  ('01','32','kilopascal',dict(min_value=-8.192,max_value=8.19175),'The declared range is in Pa, but the formula gives kPa.','The formula itself is correct; only the range is scaled to match its unit.'),
  ('01','54','kilopascal',dict(min_value=-32.768,max_value=32.767),'The declared range is in Pa, but the formula gives kPa.','The formula itself is correct; only the range is scaled to match its unit.')]
camel = lambda s: re.sub(r'([A-Z])', lambda m: ' ' + m.group(1).lower(), s)
sha = lambda b: hashlib.sha256(b).hexdigest()
js = lambda o: json.dumps(o, sort_keys=True, separators=(',', ':')) if o else None
def num(x):
    if isinstance(x, float) and x == int(x): x = int(x)
    return f'{x:.10g}' if isinstance(x, float) else str(x)

def formula(f):
    """Human-readable formula. B1 is the first data byte after the service and identifier echo."""
    bix, n = f.get('bix', 0), f['len']; s = bix // 8; e = (bix + n - 1) // 8 + 1
    if f.get('blsb') and n > 8:
        c = (n + 7) // 8; idx = list(range(s, s + c))[::-1] + list(range(s + c, e))
    else: idx = list(range(s, e))
    b = [f'B{i+1}' for i in idx]
    raw = f'({b[0]}…{b[-1]} as one number)' if len(b) > 4 else b[0] if len(b) == 1 else '(' + ' + '.join(x if i == len(b)-1 else f'{x}×{256**(len(b)-1-i)}' for i, x in enumerate(b)) + ')'
    total = len(idx) * 8; sh = total - (bix - s * 8) - n
    if sh or n != total: raw = f'({raw if sh == 0 else f"({raw} >> {sh})"} & 0x{(1 << n) - 1:X})'
    if f.get('sign'): raw = f'signed{n}' + (raw if raw.startswith('(') else f'({raw})')
    if f.get('mul', 1) != 1: raw += f' × {num(f["mul"])}'
    if f.get('div', 1) != 1: raw += f' ÷ {num(f["div"])}'
    a = f.get('add', 0)
    if a: raw += f' {"+" if a > 0 else "−"} {num(abs(a))}'
    return raw[1:-1] if raw.startswith('(') and raw.endswith(')') and raw.count('(') == 1 else raw

def address(c):
    h, rax, eax = c['hdr'], c.get('rax') or '', c.get('eax') or ''
    if c.get('proto') == '14230': return 'kwp2000', h, rax, eax
    if len(h) != 4: return 'can11', h, rax, eax
    pri = int(c.get('pri', '18'), 16) & 0x1F; rx = ''
    if rax:
        r = int(rax, 16)
        rx = f'{r & 0x1FFFFFFF:08X}' if r > 0xFFFFFF else f'{(pri << 24) | (0x00DAF100 if r <= 255 else 0) | r:08X}'
    return 'can29', f'{pri:02X}{h}{c.get("tst", "F1").zfill(2)}', rx, eax

Y0, Y1, TODAY = 1996, 2030, 2026
def match(y, f):
    lo, hi, one = f.get('from'), f.get('to'), y in (f.get('years') or [])
    if lo is not None and hi is not None: return (lo <= y <= hi if lo <= hi else y >= lo or y <= hi) or one
    return (hi is not None and y <= hi) or (lo is not None and y >= lo) or one
def years(c):
    """(status, text of confirmed years). `dbg` marks a command as unconfirmed; `dbgfilter` does so for some years."""
    app = [y for y in range(Y0, Y1 + 1) if not c.get('filter') or match(y, c['filter'])]
    ok = [] if c.get('dbg') else [y for y in app if not (c.get('dbgfilter') and match(y, c['dbgfilter']))]
    if ok and ok[-1] != Y1: ok = [y for y in ok if y <= TODAY]
    if not ok: return ('unconfirmed', None)
    out, a, p = [], ok[0], ok[0]
    for y in ok[1:] + [None]:
        if y is not None and y == p + 1: p = y; continue
        out.append('years not stated' if a == Y0 and p == Y1 else f'up to {p}' if a == Y0 else f'{a} on' if p == Y1 else f'{a}' if a == p else f'{a}–{p}')
        a = p = y
    return 'confirmed', ', '.join(out)
def ecu_label(j, c):
    best, bs = None, -1
    for e in j.get('ecu', []):
        if e['hdr'] != c['hdr'] or e.get('filter') or any(k in e and e[k] != c.get(k) for k in ('eax', 'rax')): continue
        s = ('eax' in e) + ('rax' in e)
        if s > bs: best, bs = e, s
    return camel(best['type']).capitalize() if best else None
def reach(f):
    n = f['len']; r = (-(1 << n-1), (1 << n-1) - 1) if f.get('sign') else (0, (1 << n) - 1); k = f.get('mul', 1) / f.get('div', 1)
    return sorted(x * k + f.get('add', 0) for x in r)
def phys(f):
    b = BASE.get(f.get('unit'))
    if not b: return None
    k, a, m = f.get('mul', 1) / f.get('div', 1), f.get('add', 0), 1 << min(f['len'], 16)
    return b[0], a * b[1] + b[2], (m / 2 * k + a) * b[1] + b[2]
def same(p, q):
    s = max(abs(p[2] - p[1]), abs(q[2] - q[1]), 1e-9)
    return p[0] == q[0] and abs(p[1] - q[1]) <= .02 * s and abs(p[2] - q[2]) <= .02 * s
differ = lambda v: len(v) > 1 and any(not same(v[0][2], w[2]) for w in v[1:])
def clash(w):
    """Definitions of the same bits that disagree. Different reply IDs are different modules, so they cannot clash.
    A definition without a reply ID may come from any module, so it is compared with all."""
    out = []
    for rx in sorted({a[4] for a in w if a[4]}) or ['']:
        sub = [a for a in w if a[4] in (rx, '')]
        if differ(sub): out += [a for a in sub if a not in out]
    return out

def build(db):
    ix = json.load(open(f'{ROOT}/source/index.json', encoding='utf-8')); S = ix['source']
    cx = sqlite3.connect(db); cx.executescript(open(f'{ROOT}/db/schema.sql').read()); q = cx.execute
    q('INSERT INTO data_source VALUES(1,?,?,?,?,?,?)', [S[k] for k in ('key','name','url','licence','attribution','snapshot_date')])
    mk = {m['slug']: q('INSERT INTO make(slug,name) VALUES(?,?)', (m['slug'], m['name'])).lastrowid for m in ix['makes']}
    files = {}
    for v in ix['vehicles']:
        if 'file' in v: files[v['file']] = open(f'{ROOT}/source/{v["file"]}', 'rb').read()
    data = {k: json.loads(b) for k, b in files.items()}
    used = sorted({x['fmt']['unit'] for j in data.values() for c in j['commands'] for x in c['signals'] if 'unit' in x['fmt']})
    for u in used:
        a, b = LABELS.get(u, (None, None))
        q('INSERT INTO unit VALUES(?,?,?,?,?,?)', (u, '' if u in LABELS or u in ('scalar','unknown') else SYMBOL.get(u) or camel(u), BASE[u][0] if u in BASE else None, a, b,
          'The source does not know this unit. Show "unit not known".' if u == 'unknown' else 'label0 is shown for raw 0. Order inferred from the unit name; agrees with the readiness bits of PID 01.' if u in LABELS else None))
    addr, cmd, sig, vid, flags, across = {}, {}, {}, {}, set(), collections.defaultdict(list)
    std = collections.defaultdict(list)
    for v in ix['vehicles']:
        fid = None
        if 'file' in v: fid = q('INSERT INTO source_file(source_id,path,upstream_url,upstream_commit,sha256) VALUES(1,?,?,?,?)', ('source/' + v['file'], v.get('upstream_url'), v.get('upstream_commit'), sha(files[v['file']]))).lastrowid
        me = vid[v['slug']] = q('INSERT INTO vehicle(make_id,slug,name,scope,source_file_id,has_signals,variant_of,variant_from,variant_to) VALUES(?,?,?,?,?,?,?,?,?)',
            (mk.get(v.get('make')), v['slug'], v['name'], v['scope'], fid, int(fid is not None), vid.get(v.get('variant_of')), v.get('variant_from'), v.get('variant_to'))).lastrowid
        if fid is None: continue
        j, ids, slot = data[v['file']], collections.Counter(), collections.defaultdict(list)
        for ci, c in enumerate(j['commands']):
            (s, d), = c['cmd'].items(); d = d.upper(); t, tx, rx, eax = address(c)
            if len(d) != (4 if s == '22' else 2): raise SystemExit(f'{v["file"]}: service {s} has a missing or wrong identifier "{d}"')
            if s not in ('01','21','22'): raise SystemExit(f'{v["file"]}: service {s} is not a read service')
            ak = (t, tx, rx or None, eax or None, c.get('tst'), c.get('proto'), c.get('baud'), js(c.get('init')))
            if ak not in addr: addr[ak] = q('INSERT INTO ecu_address(transport,tx_id,rx_id,ext_addr,tester_addr,src_hdr,src_rax,src_pri,src_proto,kline_baud,kline_init) VALUES(?,?,?,?,?,?,?,?,?,?,?)', ak[:5] + (c['hdr'], c.get('rax'), c.get('pri')) + ak[5:]).lastrowid
            ck = (addr[ak], s, d, c.get('din'), c.get('dout'), int(bool(c.get('fcm1'))), c.get('tmo'))
            if ck not in cmd: cmd[ck] = q('INSERT INTO command(address_id,service,identifier,session_in,session_out,force_flow_control,timeout_hex) VALUES(?,?,?,?,?,?,?)', ck).lastrowid
            st, ok = years(c); lab = ecu_label(j, c)
            for si, x in enumerate(c['signals']):
                f, m, path = x['fmt'], x['fmt'].get('map'), x.get('path') or 'Other'; u = f.get('unit')
                if v['scope'] == 'standard' and not m: std[d].append(f)
                uid = sha(json.dumps((ak, ck[1:], x['name'], path, x.get('description'), js(f))).encode())[:20]
                if uid not in sig:
                    i = sig[uid] = q('INSERT INTO signal(uid,command_id,name,category,path,description,kind,bit_offset,bit_length,is_signed,is_little_endian,mul,div,add_,min_value,max_value,null_min,null_max,unit_key,formula_text) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
                        (uid, cmd[ck], x['name'], path.split('.')[0], path, x.get('description'), 'enum' if m else 'boolean' if u in LABELS and f['len'] == 1 else 'number', f.get('bix', 0), f['len'], int(bool(f.get('sign'))), int(bool(f.get('blsb'))),
                         f.get('mul', 1), f.get('div', 1), f.get('add', 0), None if m else f.get('min', 0), f.get('max'), f.get('nullmin'), f.get('nullmax'), u, formula(f))).lastrowid
                    q('INSERT INTO signal_fts(rowid,name,path,identifier) VALUES(?,?,?,?)', (i, x['name'], x.get('path') or '', d))
                    for k, e in (m or {}).items():
                        e = e if isinstance(e, dict) else {'value': str(e)}
                        q('INSERT INTO enum_value VALUES(?,?,?,?)', (i, int(k), e.get('value') or e.get('description'), e.get('description') or e.get('value')))
                    fl = lambda r, s_, t_: flags.add((r, s_, i, None, t_))
                    if not rx: fl('NO_REPLY_ID', 'info', f'The source gives no reply ID for request ID {tx}.')
                    if tx == '7DF': fl('FUNCTIONAL_ADDRESS', 'warning', 'Sent to the broadcast ID 7DF, so more than one module may answer.')
                    if u == 'unknown': fl('UNKNOWN_UNIT', 'warning', 'The source marks the unit as unknown.')
                    if f.get('bix', 0) + f['len'] > 4095 * 8: fl('IMPOSSIBLE_POSITION', 'error', f'Starts at data byte {f.get("bix", 0) // 8 + 1}, but an ISO-TP reply holds at most 4,095 bytes.')
                    if c.get('din'): fl('NEEDS_SESSION', 'info', f'Needs diagnostic session {c["din"]} before the request.')
                    if not m:
                        lo, hi, r = f.get('min', 0), f['max'], reach(f)
                        if lo >= hi: fl('EMPTY_RANGE', 'warning', f'Declared minimum {lo} is not below maximum {hi}.')
                        elif r[1] < lo or r[0] > hi: fl('FORMULA_OUTSIDE_RANGE', 'error', f'The formula can only give {r[0]:g} to {r[1]:g}, but the declared range is {lo:g} to {hi:g}.')
                        elif hi > r[1] * 1.02 + 1: fl('RANGE_UNREACHABLE', 'warning', f'Declared maximum {hi:g} cannot be reached; the formula stops at {r[1]:g}.')
                i = sig[uid]; ids[x['id']] += 1
                q('INSERT INTO vehicle_signal(vehicle_id,signal_id,source_signal_id,status,year_filter,debug_filter,confirmed_years,poll_interval_s,ecu_label,suggested_metric,is_hidden,source_pointer) VALUES(?,?,?,?,?,?,?,?,?,?,?,?)',
                  (me, i, x['id'], 'standard' if v['scope'] == 'standard' else st, js(c.get('filter')), js(c.get('dbgfilter')), ok, c['freq'], lab, x.get('suggestedMetric'), int(bool(x.get('hidden'))), f'/commands/{ci}/signals/{si}'))
                p = phys(f) if not m and v['scope'] != 'standard' else None
                if p:
                    k = (tx, eax, s, d, f.get('bix', 0), f['len']); row = (i, x['name'], p, u, rx)
                    slot[k + (js(c.get('filter')),)].append(row)
                    if v['scope'] == 'model': across[(v['make'],) + k].append(row)
        for k, n in ids.items():
            if n > 1: flags.add(('DUPLICATE_SOURCE_ID', 'info', None, me, f'{k} is defined {n} times, usually for different years or modules.'))
        for k, w in slot.items():
            w = clash(w)
            if w:
                r, sv = ('CONFLICT_IN_VEHICLE', 'error') if v['scope'] == 'model' else ('CONFLICT_IN_SHARED_LIST', 'warning')
                flags.add((r, sv, w[0][0], me, f'{k[2]} {k[3]} at {k[0]}: the same bits are defined as ' + ' and '.join(sorted({f'"{a[1]}" ({a[3]}, half scale = {a[2][2]:.6g})' for a in w})) + '.'))
    for k, w in across.items():
        w = clash(w)
        if w:
            n = len({(a[3], round(a[2][1], 3), round(a[2][2], 3)) for a in w})
            for i in {a[0] for a in w}: flags.add(('CONFLICT_BETWEEN_MODELS', 'warning', i, None, f'{k[3]} {k[4]} at {k[1]}: {k[0]} models disagree on the scale ({n} versions). May be a generation difference or a mistake.'))
    for i, d, bo, bl, mu, di, ad, sn, un in q("SELECT s.id,c.identifier,bit_offset,bit_length,mul,div,add_,is_signed,unit_key FROM signal s JOIN command c ON c.id=s.command_id WHERE c.service='22' AND c.identifier LIKE 'F4__' AND s.kind='number' AND bit_length>=8 AND c.identifier<>'F45D'").fetchall():
        p = phys(dict(len=bl, mul=mu, div=di, add=ad, sign=sn, unit=un))
        pc = [z for z in (phys(f) for f in std.get(d[2:], []) if f.get('bix', 0) == bo and f['len'] == bl) if z and p and z[0] == p[0]]
        if pc and not any(same(p, z) for z in pc): flags.add(('DIFFERS_FROM_SAE_MIRROR', 'warning', i, None, f'DID {d} mirrors standard PID {d[2:]}, but the scale differs from the standard one.'))
    for s, d, u, fix, why, ev in OVERRIDES:
        i, = q('SELECT s.id FROM signal s JOIN command c ON c.id=s.command_id JOIN vehicle_signal vs ON vs.signal_id=s.id JOIN vehicle v ON v.id=vs.vehicle_id WHERE v.scope=\'standard\' AND c.service=? AND c.identifier=? AND s.unit_key=?', (s, d, u)).fetchone()
        bo, n, sg, le, mu, di, ad = q('SELECT bit_offset,bit_length,is_signed,is_little_endian,mul,div,add_ FROM signal WHERE id=?', (i,)).fetchone()
        txt = formula(dict(bix=bo, len=n, sign=sg, blsb=le, mul=fix.get('mul', mu), div=fix.get('div', di), add=fix.get('add_', ad)))
        q(f'INSERT INTO signal_override(signal_id,{",".join(fix)},formula_text,reason,evidence) VALUES(?,{",".join("?" * len(fix))},?,?,?)', (i, *fix.values(), txt, why, ev))
    flags = sorted(flags, key=lambda a: (a[0], a[2] or 0, a[3] or 0, a[4]))
    cx.executemany('INSERT INTO quality_flag(rule,severity,signal_id,vehicle_id,detail) VALUES(?,?,?,?,?)', flags)
    cx.executemany('INSERT INTO meta VALUES(?,?)', [('schema_version', '1'), ('catalogue_version', ix['catalogue_version']), ('snapshot_date', S['snapshot_date'])])
    cx.commit(); q('ANALYZE'); cx.commit(); q('VACUUM')
    if q('PRAGMA integrity_check').fetchone()[0] != 'ok' or q('PRAGMA foreign_key_check').fetchall(): raise SystemExit('database check failed')
    g = lambda s: dict(q(s).fetchall())
    man = dict(pack='lkdiag-pid-pack', catalogue_version=ix['catalogue_version'], schema_version=1, snapshot_date=S['snapshot_date'],
        table_rows={t: q(f'SELECT count(*) FROM {t}').fetchone()[0] for t in ('source_file','make','vehicle','ecu_address','command','unit','signal','enum_value','vehicle_signal','signal_override','quality_flag','j1939_pgn','j1939_spn')},
        vehicle_signals=g("SELECT v.scope||':'||status,count(*) FROM vehicle_signal vs JOIN vehicle v ON v.id=vs.vehicle_id GROUP BY 1"),
        commands_by_transport=g('SELECT transport,count(*) FROM command c JOIN ecu_address a ON a.id=c.address_id GROUP BY 1'), commands_by_service=g('SELECT service,count(*) FROM command GROUP BY 1'),
        vehicles=g("SELECT CASE WHEN variant_of IS NOT NULL THEN 'year_variant' ELSE scope END||CASE has_signals WHEN 1 THEN ':with data' ELSE ':no data yet' END,count(*) FROM vehicle GROUP BY 1"),
        quality_flags=g("SELECT rule||' ('||severity||')',count(*) FROM quality_flag GROUP BY 1 ORDER BY 2 DESC"),
        signal_uid_digest=sha('\n'.join(r[0] for r in q('SELECT uid FROM signal ORDER BY uid')).encode()))
    return cx, man

if __name__ == '__main__':
    check = '--check' in sys.argv; out = f'{ROOT}/db/pid_catalogue.sqlite'; fd, tmp = tempfile.mkstemp(suffix='.sqlite', dir=None if check else f'{ROOT}/db'); os.close(fd); os.remove(tmp)
    cx, man = build(tmp)
    if check:
        cx.close(); os.remove(tmp); old = json.load(open(f'{ROOT}/manifest.json')); bad = [k for k in man if man[k] != old.get(k)]
        print('OK: rebuild matches manifest.json' if not bad else f'DIFFERENT: {bad}'); sys.exit(bool(bad))
    with open(f'{ROOT}/audit/quality_flags.csv', 'w', newline='', encoding='utf-8') as f:
        w = csv.writer(f); w.writerow(['rule','severity','vehicle','signal','signal_uid','send_id','service','identifier','detail'])
        w.writerows(cx.execute("SELECT f.rule,f.severity,v.slug,s.name,s.uid,a.tx_id,c.service,c.identifier,f.detail FROM quality_flag f LEFT JOIN vehicle v ON v.id=f.vehicle_id LEFT JOIN signal s ON s.id=f.signal_id LEFT JOIN command c ON c.id=s.command_id LEFT JOIN ecu_address a ON a.id=c.address_id ORDER BY CASE f.severity WHEN 'error' THEN 0 WHEN 'warning' THEN 1 ELSE 2 END,f.rule,f.id"))
    cx.close(); os.replace(tmp, out); json.dump(man, open(f'{ROOT}/manifest.json', 'w'), indent=2, ensure_ascii=False); print(json.dumps(man, indent=1, ensure_ascii=False))
