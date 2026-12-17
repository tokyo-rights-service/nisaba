#!/bin/sh
# Run from the repository root after building the desktop binary.
# Use a private display so input events can never reach the user's desktop.
set -eu
export GPUI_ALLOW_SOFTWARE=1 LIBGL_ALWAYS_SOFTWARE=true
unset WAYLAND_DISPLAY
# Existing UI checks use Japanese captions and exact control positions.
export LC_MESSAGES=ja_JP.UTF-8
unset LC_ALL
exec xvfb-run -a -s '-screen 0 1160x780x24 -nolisten tcp' python3 - "${1:-target/debug/nisaba}" <<'PY'
from contextlib import contextmanager
import ctypes as c
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import time

x11 = c.CDLL('libX11.so.6')
xt = c.CDLL('libXtst.so.6')
x11.XOpenDisplay.restype = c.c_void_p
display = c.c_void_p(x11.XOpenDisplay(None))
if not display:
    raise RuntimeError('Failed to open Xvfb')


def flush():
    x11.XSync(display, 0)
    time.sleep(0.2)


def click(x, y):
    xt.XTestFakeMotionEvent(display, -1, x, y, 0)
    flush()
    for down in (1, 0):
        xt.XTestFakeButtonEvent(display, 1, down, 0)
    flush()


def key(letter, ctrl=False):
    control = x11.XKeysymToKeycode(display, 0xffe3)
    code = x11.XKeysymToKeycode(display, ord(letter))
    if ctrl:
        xt.XTestFakeKeyEvent(display, control, 1, 0)
    for down in (1, 0):
        xt.XTestFakeKeyEvent(display, code, down, 0)
    if ctrl:
        xt.XTestFakeKeyEvent(display, control, 0, 0)
    flush()


def special(symbol, modifiers=()):
    events = [*modifiers, symbol]
    for down, sequence in [(1, events), (0, reversed(events))]:
        for keysym in sequence:
            xt.XTestFakeKeyEvent(display, x11.XKeysymToKeycode(display, keysym), down, 0)
    flush()


@contextmanager
def document(name, source):
    with TemporaryDirectory() as directory:
        path = Path(directory) / name
        path.write_bytes(source.encode())
        env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory, NISABA_SEERE_DIR=directory)
        app = subprocess.Popen([sys.argv[1], path], env=env)
        try:
            time.sleep(2)
            if app.poll() is not None:
                raise RuntimeError('nisaba exited before input')

            def check(expected):
                for _ in range(40):
                    if app.poll() is None and path.read_bytes() == expected.encode():
                        return
                    time.sleep(0.05)
                raise AssertionError((name, expected[-160:], path.read_bytes()[-240:]))

            yield check
            print(name, 'OK')
        finally:
            app.terminate()
            app.wait(timeout=5)


def undo_save():
    key('z', True)
    key('s', True)


def large_document(mb):
    assert 100 <= mb <= 1000
    with TemporaryDirectory() as directory:
        path = Path(directory) / '大容量.tsv'
        journal = Path(directory) / 'recovery' / 'session.v1'
        env = dict(os.environ, NISABA_STATE_DIR=directory,
                   XDG_RUNTIME_DIR=directory, NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
        bom = b'\xef\xbb\xbf'
        block = '00123\t麦の歌\t\t12500\t\r\n'.encode() * 40000
        tail = '0000\t末尾'.encode()
        with path.open('wb') as out:
            out.write(bom)
            for _ in range(mb):
                out.write(block)
            out.write(tail)
        original = path.stat()

        def stream():
            row = journal.read_bytes().splitlines()[-1]
            return json.loads(row.split(b'\t', 1)[1])[1]['document']['body']['Stream']

        def wait_for(predicate):
            for _ in range(450):
                assert app.poll() is None, app.returncode
                if predicate():
                    return
                time.sleep(.2)
            raise AssertionError('Timed out waiting for reading or saving')

        app = subprocess.Popen([sys.argv[1], path], env=env)
        try:
            time.sleep(.55)
            click(77, 183)  # Pause before the last chunk
            click(842, 257)
            special(0xff0d)
            key('p')
            click(153, 55)
            key('s', True)
            key('z', True)
            key('y', True)
            special(ord('j'), (0xffe3, 0xffe1))
            special(0xffc5)
            special(0xff57, (0xffe3,))
            key('x')
            key('s', True)  # partial save must also be denied from the split
            key('z', True)
            time.sleep(2.5)
            assert path.stat().st_ino == original.st_ino
            record = json.loads(journal.read_bytes().splitlines()[-1].split(b'\t', 1)[1])[1]
            split = record['view']['extra']['split']
            assert split['focused'] and split['page']['start'] > 0, split
            paused = stream()
            assert 0 < paused['consumed'] < paused['total'] == original.st_size, paused
            assert paused['patches'] == [[{'start': 6, 'end': 15}, 'p']], paused
            assert journal.stat().st_size < 8192
        finally:
            app.kill()
            app.wait(timeout=5)

        # Recover the edited prefix after a crash. Resume from the original
        # byte offset, which differs from the length of the edited document.
        app = subprocess.Popen([sys.argv[1]], env=env)
        try:
            time.sleep(2)
            special(ord('u'), (0xffe3, 0xffe1))
            click(77, 183)
            wait_for(lambda: stream()['consumed'] == original.st_size)
            click(967, 98)  # Raw
            click(1095, 182)  # Last
            key('z')
            key('s', True)
            wait_for(lambda: path.stat().st_ino != original.st_ino)
            with path.open('rb') as saved:
                first = bom + block.replace('麦の歌'.encode(), b'p', 1)
                assert saved.read(len(first)) == first
                for i in range(1, mb):
                    assert saved.read(len(block)) == block, i
                assert saved.read() == tail + b'z'
            print('Stream, crash, resume and byte comparison OK', original.st_size, flush=True)
        finally:
            app.kill()
            app.wait(timeout=5)


def virtual_table():
    with TemporaryDirectory() as directory:
        path = Path(directory) / '表.tsv'
        source = (b'\xef\xbb\xbf' + '00123\t麦の歌\t\t12500\t\r\n'.encode() * 400000
                  + '0000\t末尾'.encode())
        path.write_bytes(source)
        env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory, NISABA_SEERE_DIR=directory)
        app = subprocess.Popen([sys.argv[1], path], env=env)
        try:
            time.sleep(2.5)
            xt.XTestFakeMotionEvent(display, -1, 810, 340, 0)
            flush()
            for i in range(190):
                for down in (1, 0):
                    xt.XTestFakeButtonEvent(display, 5, down, 0)
                if i % 20 == 0:
                    x11.XFlush(display)
                    time.sleep(.08)
            flush()
            for letter, y in (('p', 325), ('x', 320)):
                if letter == 'x':
                    click(1095, 182)
                    time.sleep(1)
                click(842, y)
                special(0xff0d)
                key(letter)
                click(153, 55)
                key('s', True)
                time.sleep(1.5)
                assert app.poll() is None, app.returncode
                result = path.read_bytes()
                off = result.index(letter.encode())
                assert off > (150 * 25 if letter == 'p' else len(source) - 65536)
                assert source[off:off + 9] == '麦の歌'.encode()
                assert result == source[:off] + letter.encode() + source[off + 9:]
                source = result
            print('Virtual rows and last page OK', flush=True)
        finally:
            app.kill()
            app.wait(timeout=5)


def markdown():
    note = '\ufeff# 定例会\r\n\r\n- [ ] 修正\n説明  \n続き\n\n|列|値|\n|---|---|\n|甲|乙|\n\n~~~text\n- [ ] 例\n|a|b|\n~~~'
    with document('定例会.md', note) as check:
        click(610, 308)  # preview checkbox
        key('s', True)
        check(note.replace('[ ]', '[x]', 1))
        undo_save()
        check(note)
        click(1064, 98)  # inline
        click(825, 98)  # source only
        click(982, 98)  # preview only
        key('q')
        key('s', True)
        check(note)
        click(115, 230)  # jump to the heading in the preview
        key('x')
        key('s', True)
        check(note.replace('# 定例会', 'x'))
        undo_save()
        check(note)

    with document('リスト.markdown', '- [x] 済') as check:
        special(0xff57)
        special(0xff0d)
        key('s', True)
        check('- [x] 済\n- [ ] ')
        special(0xff0d)
        key('s', True)
        check('- [x] 済\n')
        undo_save()
        check('- [x] 済\n- [ ] ')

    source = '00123\t麦|秋\t\t12500'
    with document('貼り付け.md', source) as check:
        key('a', True)
        click(125, 180)
        key('s', True)
        check('**' + source + '**')
        undo_save()
        check(source)
        key('a', True)
        key('c', True)
        special(ord('v'), (0xffe3, 0xffe1))
        special(0xff1b)
        key('s', True)
        check(source)
        click(445, 180)
        special(0xff0d)
        key('s', True)
        check('| 列1 | 列2 | 列3 | 列4 |\n| --- | --- | --- | --- |\n| 00123 | 麦\\|秋 |  | 12500 |\n')
        undo_save()
        check(source)
        key('a', True)
        key('v', True)
        key('s', True)
        check(source)


def json_documents():
    enter, esc, ctrl, shift = 0xff0d, 0xff1b, 0xffe3, 0xffe1

    def apply_save():
        special(enter, (ctrl,))
        key('s', True)

    data = '{"price":1.00,"code":"00123","n":null,"n":false}'
    with document('書誌.json', data) as check:
        click(842, 317)
        special(enter)
        key('8')
        apply_save()
        check(data.replace('1.00', '8'))
        click(825, 317)  # price after replacing 1.00 with 8
        special(enter)
        key('9')
        special(enter, (ctrl,))
        key('s', True)
        check(data.replace('1.00', '9'))
        undo_save()
        check(data.replace('1.00', '8'))
        undo_save()
        check(data)
        click(71, 180)
        key('s', True)
        check('{\n  "price": 1.00,\n  "code": "00123",\n  "n": null,\n  "n": false\n}')
        click(124, 180)
        key('s', True)
        check(data)
        undo_save()
        check('{\n  "price": 1.00,\n  "code": "00123",\n  "n": null,\n  "n": false\n}')
        undo_save()
        check(data)

    t5 = '\ufeff' + r'{"works":[{"code":"00123","title":"\u9ea6","price":1.00,"n":null,"n":false}]}'
    with document('作品.json', t5) as check:
        click(850, 416)  # title
        click(980, 180)
        key('x', True)  # cut is unavailable from the tree
        special(ord('p'), (ctrl, shift))
        for ch in 'edit.cut':
            key(ch)
        special(enter)
        special(esc)
        key('s', True)
        check(t5)
        special(esc)
        key('a', True)
        key('v', True)
        key('s', True)
        check('\ufeff$.works[0].title')
        undo_save()
        check(t5)
        click(850, 416)
        special(enter)
        key('8')
        apply_save()  # string to number is not implicit
        check(t5)
        click(328, 140)
        apply_save()
        check(t5.replace(r'"\u9ea6"', '8'))
        undo_save()
        check(t5)
        click(850, 416)
        special(enter)
        special(ord("'"), (shift,))
        key('a')
        special(ord("'"), (shift,))
        apply_save()
        check(t5.replace(r'\u9ea6', 'a'))
        undo_save()
        check(t5)

    lines = '\ufeff{"id":1,"title":"麦"}\r\n{"id":2,"title":}\n{"id":3,"title":"星の手帳"}\r\n'
    with document('行別.ndjson', lines) as check:
        click(1070, 216)  # diagnostic on the broken second record
        click(1077, 98)   # tree only
        special(enter)
        key('7')
        apply_save()
        check(lines)
        special(esc)
        click(842, 416)   # valid third record, id
        special(enter)
        key('7')
        apply_save()
        check(lines.replace('"id":3', '"id":7'))
        undo_save()
        check(lines)

    comments = '{ // 見出し\r\n  "title": "麦", /* 価格 */ "price": 1.00,\n}'
    with document('コメント.jsonc', comments) as check:
        # Double-click the number in a JSONC tree with a trailing comma.
        xt.XTestFakeMotionEvent(display, -1, 849, 350, 0)
        flush()
        for down in (1, 0, 1, 0):
            xt.XTestFakeButtonEvent(display, 1, down, 0)
        flush()
        key('7')
        apply_save()
        check(comments.replace('1.00', '7'))
        undo_save()
        check(comments)
        click(123, 180)
        key('s', True)
        check('{// 見出し\r\n"title":"麦",/* 価格 */"price":1.00,}')
        undo_save()
        check(comments)

    with document('配列.json', '[' + '0,' * 840 + '1]') as check:
        click(606, 249)  # collapse root
        special(0xff53)  # expand root
        special(0xff57)  # last visible node
        special(enter)
        key('9')
        apply_save()
        check('[' + '0,' * 840 + '9]')


def request_close(target=None):
    # Xvfb has no window manager. Deliver the same WM_DELETE_WINDOW message
    # that a window manager sends when the user closes the title bar.
    children = c.POINTER(c.c_ulong)()
    count = c.c_uint()
    parent, root = c.c_ulong(), c.c_ulong()
    x11.XQueryTree(display, x11.XDefaultRootWindow(display), c.byref(root),
                   c.byref(parent), c.byref(children), c.byref(count))
    for win in children[:count.value]:
        if target and win != target:
            continue
        geometry = [c.c_int() for _ in range(7)]
        if not x11.XGetGeometry(display, win, *map(c.byref, geometry)):
            continue
        if geometry[3].value < 500:
            continue
        event = (c.c_long * 24)()
        event[0] = 33  # ClientMessage
        event[3] = display.value
        event[4] = win
        event[5] = x11.XInternAtom(display, b'WM_PROTOCOLS', 0)
        event[6] = 32
        event[7] = x11.XInternAtom(display, b'WM_DELETE_WINDOW', 0)
        x11.XSendEvent(display, win, 0, 0, c.byref(event))
        flush()
        return
    raise AssertionError('Missing app window')


def slide(x, y, end, end_y=None):
    end_y = y if end_y is None else end_y
    xt.XTestFakeMotionEvent(display, -1, x, y, 0)
    flush()
    xt.XTestFakeButtonEvent(display, 1, 1, 0)
    for fraction in (.2, .5, .8, 1):
        flush()
        xt.XTestFakeMotionEvent(display, -1, round(x + (end - x)*fraction), round(y + (end_y - y)*fraction), 0)
    flush()
    xt.XTestFakeButtonEvent(display, 1, 0, 0)
    flush()


def panes_check(formats_only=False, tools_only=False, actions_only=False, recovery_only=False):
    def window_id(label):
        children = c.POINTER(c.c_ulong)()
        count = c.c_uint()
        parent, root = c.c_ulong(), c.c_ulong()
        x11.XQueryTree(display, x11.XDefaultRootWindow(display), c.byref(root),
                       c.byref(parent), c.byref(children), c.byref(count))
        for win in children[:count.value]:
            name = c.c_char_p()
            if x11.XFetchName(display, win, c.byref(name)) and name.value:
                if label.encode() in name.value:
                    return win
        return None

    def focus(label):
        for _ in range(30):
            win = window_id(label)
            if win:
                time.sleep(.55)
                x11.XRaiseWindow(display, win)
                x11.XSetInputFocus(display, win, 1, 0)
                flush()
                return
            time.sleep(.1)
        raise AssertionError(label)

    def combo(letter):
        special(ord(letter), (0xffe3, 0xffe1))

    def switch():
        special(0xffc5)  # F8

    @contextmanager
    def start(*paths, title='プレビュー版'):
        app = subprocess.Popen([sys.argv[1], *paths], env=env)
        try:
            focus(title)
            time.sleep(.8)
            yield app
        finally:
            if app.poll() is None:
                app.kill()
            app.wait(timeout=5)

    def records():
        return [json.loads(line.split(b'\t', 1)[1]) for line in journal.read_bytes().splitlines()]

    def quit_main(app, dirty=False):
        focus('プレビュー版')
        request_close(window_id('プレビュー版'))
        if dirty:
            time.sleep(.35)  # wait for the quit prompt to replace the toolbar
            click(353, 55)
        assert app.wait(timeout=6) == 0

    @contextmanager
    def detached(name, source):
        with document(name, source) as check:
            combo('n')
            focus('別窓')
            yield check

    enter, ctrl, esc = 0xff0d, 0xffe3, 0xff1b

    def type_word(word):
        for letter in word:
            key(letter)

    def command(word):
        combo('p')
        type_word(word)
        special(enter)

    if os.environ.get('NISABA_TEST_PAGING_ONLY'):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / 'events.log'
            journal = root / 'recovery' / 'session.v1'
            env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                       NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
            # Each 64 KiB page ends exactly at a CRLF boundary.
            row = b'abcdef012345678901234567890123\r\n'
            rows = int(os.environ.get('NISABA_PAGING_ROWS', 280_000))
            assert 280_000 <= rows <= 30_000_000
            source = row * rows
            path.write_bytes(source)
            block = 65536
            with start(path) as app:
                def expect(action, matches):
                    view = None
                    for _ in range(100):
                        assert app.poll() is None, app.returncode
                        if journal.exists():
                            record = records()[2][1]
                            stream = record['document']['body']['Stream']
                            assert not stream['patches'], (action, stream['patches'])
                            view = record['view']
                            if stream['consumed'] == len(source) and matches(view):
                                return view
                        time.sleep(.1)
                    raise AssertionError((action, view))

                expect('load', lambda v: v['page'] == {'start': 0, 'end': block})
                special(0xff56)
                expect('Page Down', lambda v: v['page']['start'] == v['head'] == block)
                special(0xff52)
                expect('up from boundary', lambda v: v['head'] == block - len(row))
                special(0xff50, (ctrl,))
                special(0xff56)
                for _ in range(2):
                    special(0xff54)
                special(0xff52)
                expect('near start', lambda v: v['head'] == block + len(row) and v['page']['start'] < block)
                for _ in range(3):
                    special(0xff52)
                expect('cross backward', lambda v: v['head'] == block - 2 * len(row))
                special(0xff50, (ctrl,))
                special(0xff56)
                special(0xff55)  # Page Up places the caret at the end of page one.
                expect('Page Up', lambda v: v['head'] == v['page']['end'] == block)
                for _ in range(2):
                    special(0xff52)
                special(0xff54)
                expect('near end', lambda v: v['head'] == block - len(row) and v['page']['end'] > block)
                for _ in range(3):
                    special(0xff54)
                expect('cross forward', lambda v: v['head'] == block + 2 * len(row))

                special(0xff50, (ctrl,))
                expect('first', lambda v: v['head'] == 0 and v['page']['end'] == block)
                click(1126, 704)  # Vertical track near the bottom
                expect('scroll', lambda v: v['page']['end'] > block)
                click(220, 666)  # The previous last rows must still be in view.
                expect('preserve viewport', lambda v: block - 8 * len(row) <= v['head'] <= block)
                # Reaching the next edge must evict old rows without skipping any visible ones.
                click(1126, 704)
                shifted = expect('slide', lambda v: v['page']['end'] > 2 * block)['page']
                assert 0 < shifted['start'] and shifted['end'] - shifted['start'] <= 2 * block
                click(220, 666)
                expect('slide viewport', lambda v: 2 * block - 8 * len(row) <= v['head'] <= 2 * block)
                special(0xff57, (ctrl,))
                last = expect('last', lambda v: v['head'] == len(source))['page']['start']
                click(1126, 242)  # Vertical track near the top
                expect('scroll up', lambda v: v['page']['start'] < last)
                click(220, 271)
                expect('preserve top rows', lambda v: last <= v['head'] <= last + 8 * len(row))
                key('g', True)
                type_word('200001')
                special(enter)
                expect('Ctrl+G', lambda v: v['anchor'] == v['head'] == 200_000 * len(row))
                combo('n')
                focus('別窓')
                key('g', True)
                type_word(str(rows - 4))
                special(enter)
                def child_head(v):
                    return v.get('extra', {}).get('window', {}).get('cursor', {}).get('head')
                expect('detached Ctrl+G', lambda v: child_head(v) == (rows - 5) * len(row)
                       and v['head'] == 200_000 * len(row))
                special(0xff50, (ctrl,))
                special(0xff56)
                special(0xff52)
                expect('detached up from boundary', lambda v: child_head(v) == block - len(row)
                       and v['head'] == 200_000 * len(row))
                focus('プレビュー版')
                special(0xff50, (ctrl,))
                command('view.tsv')
                click(751, 325)
                expect('cell', lambda v: v['mode'] == 'Tsv' and 0 < v['head'] < block)
                special(0xff56)
                expect('Page Down in grid', lambda v: v['page']['start'] == block)
                special(0xff52)
                expect('up across grid boundary', lambda v: v['anchor'] == block - len(row))
                quit_main(app)
                assert path.read_bytes() == source
                print('Manual paging, automatic extension, viewport and distant line jump OK', flush=True)
        return

    if os.environ.get('NISABA_TEST_LANGUAGE_ONLY'):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                       NISABA_SEERE_DIR=directory, NISABA_RECOVERY='0')
            path = root / '原文_测试_한글.txt'
            source = 'id\tvalue\r\n001\t麦\r\n002\t봄'.encode()
            path.write_bytes(source)
            labels = [
                ('ja', 'プレビュー版', '別窓'),
                ('en', 'Preview', 'Separate window'),
                ('zh-CN', '预览版', '独立窗口'),
                ('ko', '미리 보기', '별도 창'),
            ]
            for locale, (_, main, other) in zip(
                    ['ja_JP.UTF-8', 'en_US.UTF-8', 'zh_CN.UTF-8', 'ko_KR.UTF-8'], labels):
                env['LC_MESSAGES'] = locale
                with start(path, title=main) as app:
                    request_close(window_id(main))
                    assert app.wait(timeout=6) == 0
            # Unsupported locale falls back to English. Change the setting in a
            # separate window and check both hosts, the saved ID and a restart.
            env['LC_MESSAGES'] = 'de_DE.UTF-8'
            with start(path, title='Preview') as app:
                combo('n')
                focus('Separate window')
                command('preferences')
                type_word('language')
                for code, main, other in labels:
                    special(enter)
                    special(0xff54)
                    special(enter)
                    focus(main)
                    focus(other)
                    assert window_id(path.name) is not None
                    assert json.loads((root/'display.json').read_bytes())['options']['language'] == code
                special(esc)
                request_close(window_id(main))
                assert app.wait(timeout=6) == 0
            with start(path, title='미리 보기') as app:
                command('preferences')
                type_word('language')
                special(enter)
                special(0xff54)  # Wrap from Korean to Follow system
                special(enter)
                focus('Preview')
                assert json.loads((root/'display.json').read_bytes()).get('options', {}).get('language', 'system') == 'system'
                special(esc)
                request_close(window_id('Preview'))
                assert app.wait(timeout=6) == 0
            assert path.read_bytes() == source
            print('Four UI languages, system fallback, both windows, persistence and source bytes OK', flush=True)
        return

    if os.environ.get('NISABA_TEST_DETECT_ONLY'):
        # Enter the second field directly without choosing a format first.
        for name, source in [
            ('明細.txt', '\ufeffid\tname\tqty\r\n001\told\t3\r\n002\tx,y\t4'),
            ('orders.TXT', '\ufeffid,name,qty\r\n001,"old",3\r\n002,"x,y",4'),
        ]:
            with document(name, source) as check:
                click(810, 247)
                special(enter)
                key('a', True)
                key('z')
                special(enter, (ctrl,))
                key('s', True)
                check(source.replace('old', 'z'))
                undo_save()
                check(source)

        with TemporaryDirectory() as directory:
            root = Path(directory)
            folder = root/'notes'
            folder.mkdir()
            a, b = folder/'a.txt', folder/'b.txt'
            prose = b'Hello, world.\nSee you soon, everyone.\n'
            a.write_bytes(prose)
            b.write_bytes(b'id,price\r\n123,400\r\n456,300')
            journal = root/'recovery'/'session.v1'
            env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                       NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
            with start(folder, a) as app:
                combo('n')
                focus('別窓')
                click(136, 306)  # open a new document from the detached tree
                assert window_id('b.txt')
                key('b', True)
                click(830, 279)
                special(enter)
                key('a', True)
                key('7')
                special(enter, (ctrl,))
                key('s', True)
                quit_main(app)
            assert a.read_bytes() == prose
            assert b.read_bytes() == b'id,price\r\n123,7\r\n456,300'
            assert [r[1]['view']['mode'] for r in records()[2:]] == ['Text', 'Csv']

        with TemporaryDirectory() as directory:
            root = Path(directory)
            bare, large = root/'data', root/'paged.txt'
            # Detection uses decoded text, including for a two-row UTF-16 file.
            csv = '\ufeffid,name\n001,麦'.encode('utf-16-le')
            bare.write_bytes(csv)
            source = b'id\tname\tvalue\r\n' + b'001\tfirst\t12345\r\n' * 510_000
            large.write_bytes(source)  # over 8 MiB, loaded in chunks
            journal = root/'recovery'/'session.v1'
            env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                       NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
            with start(bare, large) as app:
                for _ in range(150):
                    if journal.exists():
                        saved = records()[-1][1]
                        stream = saved['document']['body']['Stream']
                        if stream['consumed'] == stream['total']:
                            break
                    time.sleep(.2)
                else:
                    raise AssertionError('stream did not finish')
                assert saved['view']['mode'] == 'Tsv', saved['view']
                command('view.text')
                quit_main(app)

            def verify_modes():
                assert [r[1]['view']['mode'] for r in records()[2:]] == ['Csv', 'Text']
                assert bare.read_bytes() == csv
                assert large.read_bytes() == source

            verify_modes()
            with start() as app:
                quit_main(app)
            verify_modes()
        print('Text file detection, detached editing, streaming and manual override OK', flush=True)
        return

    if os.environ.get('NISABA_TEST_VERTICAL_ONLY') or os.environ.get('NISABA_TEST_SCROLL_ONLY'):
        # Read pixels on the private Xvfb display. A change to ViewState alone
        # would not detect a missing or off-screen thumb.
        x11.XGetImage.restype = c.c_void_p
        def thumb_at(x, y, expected=True):
            image = c.c_void_p(x11.XGetImage(display, x11.XDefaultRootWindow(display),
                                            x, y, 1, 1, c.c_ulong(-1), 2))
            assert image.value
            try:
                color = x11.XGetPixel(image, 0, 0) & 0xffffff
                assert (color == 0x586531) == expected, (x, y, hex(color), expected)
            finally:
                x11.XDestroyImage(image)

    if os.environ.get('NISABA_TEST_VERTICAL_ONLY'):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                       NISABA_SEERE_DIR=directory, NISABA_RECOVERY='0')
            path = root/'long.txt'
            source = ''.join(f'{n:03d} ' + 'ab'*130 + '\n' for n in range(150))
            path.write_text(source)
            with start(path) as app:
                thumb_at(1126, 201)
                thumb_at(1126, 699, False)
                special(0xff53, [0xffe1])  # keep the first character selected
                click(1110, 709)
                slide(1126, 201, 1126, 707)
                thumb_at(1126, 699)
                thumb_at(1126, 201, False)
                thumb_at(1110, 709)
                key('x')
                key('s', True)
                assert path.read_text() == 'x' + source[1:]
                undo_save()
                assert path.read_text() == source
                # Hiding the bars and undoing the edit must not retain a drag.
                key('a', True)
                key('x')
                thumb_at(1126, 201, False)
                key('z', True)
                special(0xff50, [ctrl])
                thumb_at(1126, 201)
                xt.XTestFakeMotionEvent(display, -1, 445, 355, 0)
                for _ in range(4):
                    for down in (1, 0):
                        xt.XTestFakeButtonEvent(display, 5, down, 0)
                flush()
                thumb_at(1126, 195, False)
                click(1126, 193)
                thumb_at(1126, 201)
                combo('j')
                click(575, 701)
                thumb_at(575, 699)
                thumb_at(1126, 231)
                combo('n')
                focus('別窓')
                click(1044, 225)
                thumb_at(1044, 230)
                slide(1044, 235, 1044, 692)
                thumb_at(1044, 683)
                thumb_at(1126, 231)
                quit_main(app)
            assert path.read_text() == source
            print('Source selection, Undo, wheel, both axes, split and detached tracks OK', flush=True)

            with start(path) as app:
                key('f', True)
                type_word('ab')
                special(enter)
                time.sleep(.5)
                click(999, 184)  # expand matching rows
                thumb_at(1126, 580)
                click(1126, 701)
                thumb_at(1126, 699)
                thumb_at(1126, 317)  # separate source viewport
                special(esc)
                quit_main(app)
            assert path.read_text() == source
            print('Find results move independently of the source OK', flush=True)

        for name, source, top, bottom in [
            ('a.tsv', ''.join(f'{n}\t' + '\t'.join(map(str, range(12))) + '\n' for n in range(150)), 202, 662),
            ('a.json', json.dumps(['abcdef'*64 + str(i) for i in range(150)], indent=2), 239, 669),
            ('a.md', '\n\n'.join(f'## Title {n}' for n in range(150)) + '\n\n~~~\n' + 'line\n'*100 + 'last\n~~~', 240, 701),
        ]:
            with TemporaryDirectory() as directory:
                env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                           NISABA_SEERE_DIR=directory, NISABA_RECOVERY='0')
                path = Path(directory)/name
                path.write_text(source)
                with start(path) as app:
                    thumb_at(1126, top)
                    if name.endswith('json'):
                        click(1110, 676)
                        thumb_at(1110, 676)
                    slide(1126, top, 1126, bottom+10)
                    thumb_at(1126, bottom)
                    thumb_at(1126, top, False)
                    if name.endswith('json'):
                        thumb_at(1110, 676)
                    click(1126, top)
                    thumb_at(1126, top)
                    combo('n')
                    focus('別窓')
                    click(1044, bottom-15)
                    thumb_at(1044, bottom-15)
                    thumb_at(1126, top)
                    quit_main(app)
                assert path.read_text() == source
                if name.endswith('tsv'):
                    # Two stacked panes cannot both fit at their minimum
                    # height. The outer track exposes the entire lower input.
                    with start(path) as app:
                        combo('k')
                        x11.XResizeWindow(display, window_id('プレビュー版'), 640, 400)
                        flush()
                        thumb_at(666, 166)
                        thumb_at(657, 236)
                        click(666, 401)
                        thumb_at(666, 399)
                        thumb_at(657, 360)
                        click(657, 394)
                        thumb_at(657, 391)
                        thumb_at(666, 399)
                        quit_main(app)
                    assert path.read_text() == source
                print(name, 'vertical track in both windows OK', flush=True)

        with TemporaryDirectory() as directory:
            env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                       NISABA_SEERE_DIR=directory, NISABA_RECOVERY='0')
            folder = Path(directory)/'tree'
            folder.mkdir()
            for i in range(130):
                (folder/(f'{i:03d}' + ('abc'*14 if i < 40 else '') + '.txt')).touch()
            with start(folder) as app:
                def tree_wheel(button):
                    xt.XTestFakeMotionEvent(display, -1, 133, 318, 0)
                    flush()
                    for _ in range(8):
                        for down in (1, 0):
                            xt.XTestFakeButtonEvent(display, button, down, 0)
                    flush()

                thumb_at(252, 211)
                thumb_at(40, 678)
                tree_wheel(5)
                thumb_at(252, 211, False)
                thumb_at(40, 678)
                click(251, 678)
                thumb_at(250, 678)
                tree_wheel(4)
                thumb_at(252, 211)
                thumb_at(250, 678)
                slide(252, 211, 252, 676)
                thumb_at(252, 671)
                thumb_at(250, 678)
                click(252, 205)
                thumb_at(250, 678)
                thumb_at(252, 211)
                combo('p')
                thumb_at(891, 281)
                click(891, 557)
                thumb_at(891, 555)
                # Wheel up with the pointer still on the list track.
                for _ in range(5):
                    for down in (1, 0):
                        xt.XTestFakeButtonEvent(display, 4, down, 0)
                flush()
                thumb_at(891, 555, False)
                special(esc)
                x11.XResizeWindow(display, window_id('プレビュー版'), 640, 400)
                flush()
                click(166, 55)
                thumb_at(595, 83)
                click(595, 425)
                thumb_at(595, 425)
                special(esc)
                command('preferences')
                thumb_at(659, 50)
                click(659, 423)
                thumb_at(659, 423)
                thumb_at(659, 50, False)
                special(esc)
                quit_main(app)
            print('Folder and palette lists, menu and settings in a short window OK', flush=True)
        return

    if os.environ.get('NISABA_TEST_SCROLL_ONLY'):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                       NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
            path = root/('abcdef0123456789'*10+'.txt')
            source = 'abcdefghijklmnopqrstuvwxyz'*16+'\nend'
            path.write_text(source)
            with start(path) as app:
                thumb_at(175, 709)
                thumb_at(1110, 709, False)
                slide(180, 709, 1123)
                thumb_at(1110, 709)
                thumb_at(175, 709, False)
                slide(260, 157, 1018)  # tab strip
                thumb_at(1010, 157)
                click(1110, 742)  # status line
                thumb_at(1100, 742)
                thumb_at(1110, 709)
                click(151, 709)
                thumb_at(175, 709)
                key('a', True)
                key('x')
                thumb_at(175, 709, False)
                key('z', True)
                click(151, 709)
                thumb_at(175, 709)
                combo('n')
                focus('別窓')
                click(995, 694)
                thumb_at(989, 694)
                click(188, 694)
                thumb_at(200, 694)
                quit_main(app)
            assert path.read_text() == source
            folder = root/'folder'
            folder.mkdir()
            path.rename(folder/path.name)
            with start(folder) as app:
                thumb_at(40, 678)
                slide(44, 678, 253)
                thumb_at(250, 678)
                click(35, 678)
                thumb_at(40, 678)
                quit_main(app)
        for name, source, y in [
            ('sample.json', '{"title":"' + 'abcdef'*105 + '"}', 676),
            ('sample.md', '~~~\n' + 'abcdef'*105 + '\n~~~', 709),
        ]:
            with TemporaryDirectory() as directory:
                path = Path(directory)/name
                path.write_text(source)
                env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                           NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
                with start(path) as app:
                    thumb_at(600, y)
                    click(1115, y)
                    thumb_at(1110, y)
                    thumb_at(160, 709)  # source stayed at the left
                    click(586, y)
                    thumb_at(600, y)
                    combo('n')
                    focus('別窓')
                    thumb_at(570, y-15)
                    slide(575, y-15, 1003)
                    thumb_at(990, y-15)
                    thumb_at(190, 694)
                    quit_main(app)
                assert path.read_text() == source
        print('Editor, tabs, status, folder, Markdown and JSON scrollbars in both windows OK', flush=True)
        return

    if os.environ.get('NISABA_TEST_RESIZE_ONLY'):
        for name, source in [('data.csv', 'a,b,c'), ('list.md', '# heading'), ('obj.json', '{"n":2}')]:
            with TemporaryDirectory() as directory:
                root = Path(directory)
                path = root/name
                path.write_text(source)
                journal = root/'recovery'/'session.v1'
                env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                           NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
                with start(path) as app:
                    slide(580, 340, 470)  # 40% source
                    key('b', True)
                    slide(259, 340, 330)  # 300px tree
                    combo('n')
                    focus('別窓')
                    slide(359, 340, 302)  # 240px tree
                    slide(601, 340, 749)  # independently move to 60%
                    quit_main(app)

                def verify():
                    rows = records()
                    assert rows[0]['layout']['workspace']['width'] == 300
                    view = rows[-1][1]['view']
                    assert view['format_split'] == 40, view
                    peer = view['extra']['window']
                    assert peer['member']['workspace']['width'] == 240, peer
                    assert peer['format']['format_split'] == 60, peer
                    assert path.read_text() == source
                verify()
                with start() as app:
                    focus('別窓')
                    quit_main(app)
                verify()
                print(name, 'two independent widths and source ratios restored', flush=True)

        with TemporaryDirectory() as directory:
            path = Path(directory)/'nested.csv'
            path.write_text('a,b')
            journal = Path(directory)/'recovery'/'session.v1'
            env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                       NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
            with start(path) as app:
                combo('j')
                slide(582, 340, 690)
                slide(360, 340, 295)
                quit_main(app)
            view = records()[-1][1]['view']
            assert view['extra']['split']['percent'] == 60 and view['format_split'] == 40, view
            print('Nested document and source dividers are independent', flush=True)

        for child in (False, True):
            values = [str(i) for i in range(1, 21)]
            with document('wide.tsv', '\t'.join(values)) as check:
                if child:
                    combo('n')
                    focus('別窓')
                    click(1014, 130)  # table only
                    slide(130, 690, 1041)
                    click(994, 245)
                else:
                    slide(618, 705, 1120)  # split view
                    click(1060, 213)
                special(enter)
                key('a', True)
                key('z')
                special(enter, (ctrl,))
                key('s', True)
                check('\t'.join(values[:-1] + ['z']))
        print('Last column reachable in split and table-only views', flush=True)
        return

    if os.environ.get('NISABA_TEST_TAB_CLOSE_ONLY'):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            a, b = root / 'one.txt', root / 'two.txt'
            a.write_bytes(b'first')
            b.write_bytes(b'second')
            journal = root / 'recovery' / 'session.v1'
            env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                       NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
            with start(a, b) as app:
                key('p', True)
                key('q')
                click(375, 142)  # one.txt, leaving two.txt pinned and dirty
                combo('j')
                switch()
                special(0xff57)
                click(197, 142)  # pinned two.txt label, not the split close tool
                click(540, 55)  # cancel and keep the split as the input target
                key('x')
                key('s', True)
                assert a.read_bytes() == b'firstx' and b.read_bytes() == b'second'
                click(197, 142)
                click(430, 55)  # discard only the background document
                header, blank, first = records()
                assert header['active'] == 1 and first[1]['view']['extra']['split']['focused']
                assert b.read_bytes() == b'second'
                click(279, 142)  # close one.txt and its linked split
                header, blank = records()
                assert header['active'] == 0 and blank[1]['document']['origin'] is None
                quit_main(app)

        with TemporaryDirectory() as directory:
            root = Path(directory)
            a = root / 'one.txt'
            a.write_bytes(b'first')
            journal = root / 'recovery' / 'session.v1'
            env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                       NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
            with start(a) as app:
                combo('n')
                focus('別窓')
                key('p', True)
                key('n', True)
                key('x')
                click(215, 174)  # close the pinned shared document only in this window
                key('y')
                click(215, 174)  # last tab, return the unsaved note to main
                assert not window_id('別窓')
                quit_main(app, True)
                header, blank, first, rescued = records()
                assert header['active'] == 1 and not header['layout']['windows']
                assert first[1]['document']['body'] == 'Saved'
                assert rescued[1]['document']['body']['Captured']['text'] == 'xy'
                assert not rescued[1]['view'].get('extra', {}).get('hidden', False)
                assert a.read_bytes() == b'first'
        print('Tab close targets, cancelled discard, split focus and detached rescue OK', flush=True)
        return

    if os.environ.get('NISABA_TEST_MENU_ONLY'):
        f10, right, down = 0xffc7, 0xff53, 0xff54
        for child in (False, True):
            original = '- [ ] 済'
            with document('メニュー.md', original) as check:
                if child:
                    combo('n')
                    focus('別窓')
                dx = 32 if child else 0
                special(0xff57)
                key('a')
                # Keyboard activation consumes Enter before Markdown continuation.
                special(f10)
                for _ in range(3):
                    special(down)
                special(enter)
                check(original + 'a')
                key('b')
                click(190+dx, 55+dx)
                click(246+dx, 188+dx)
                check(original + 'ab')
                click(175+dx, 98+dx)  # Undo
                click(124+dx, 98+dx)  # Save
                check(original + 'a')
                special(f10)
                special(right)
                special(esc)
                key('a', True)
                key('f', True)
                click(255+dx, 55+dx)
                click(309+dx, 157+dx)  # Cut is disabled with focus in Find.
                special(esc)
                special(esc)
                key('s', True)
                check(original + 'a')
                combo('j')
                switch()
                click(1028 if child else 1109, 140+dx)  # close the split
                special(0xff57)
                key('c')
                key('s', True)
                check(original + 'ac')
        for child in (False, True):
            with document('表示.tsv', 'ab\tcd') as check:
                if child:
                    combo('n')
                    focus('別窓')
                y = 130 if child else 98
                click(1014 if child else 1092, y)  # Table
                key('q')
                key('s', True)
                check('ab\tcd')
                click(895 if child else 959, y)  # Source
                special(0xff57)
                key('z')
                key('s', True)
                check('ab\tcdz')
        print('Both menu hosts, Markdown Enter, focus safety, split close and table layouts OK', flush=True)
        return

    if os.environ.get('NISABA_TEST_OPEN_ONLY'):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            state = root / 'state'
            env = dict(os.environ, NISABA_STATE_DIR=str(state), XDG_RUNTIME_DIR=directory,
                       NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
            original = '麦\r\n穂'.encode()
            first = root / '日本語 100% & #.txt'
            last = root / '-more.txt'
            folder = root / '文書 #2'
            folder.mkdir()
            nested = folder / 'do not open.txt'
            for item in first, last, nested:
                item.write_bytes(original)
            journal = state / 'recovery' / 'session.v1'
            def send(*paths):
                subprocess.run([str(Path(sys.argv[1]).resolve()), *paths], env=env,
                               cwd=root, timeout=7, check=True)
                time.sleep(.4)
            def drop(win, *paths):
                # Act as an Xdnd source on this Xvfb instance only.
                atom = lambda name: x11.XInternAtom(display, name.encode(), 0)
                source = x11.XCreateSimpleWindow(display, x11.XDefaultRootWindow(display),
                                                  0, 0, 1, 1, 0, 0, 0)
                x11.XSetSelectionOwner(display, atom('XdndSelection'), source, 0)
                xt.XTestFakeMotionEvent(display, -1, 540, 330, 0)
                def message(name, *args):
                    event = (c.c_long * 24)()
                    event[0], event[3], event[4] = 33, display.value, win
                    event[5], event[6], event[7] = atom(name), 32, source
                    for n, arg in enumerate(args):
                        event[8+n] = arg
                    x11.XSendEvent(display, win, 0, 0, c.byref(event))
                    flush()
                message('XdndEnter', 5 << 24, atom('text/uri-list'))
                message('XdndPosition', 0, (540 << 16) | 330, 0, atom('XdndActionCopy'))
                request = (c.c_long * 24)()
                for _ in range(30):
                    if x11.XCheckTypedEvent(display, 30, c.byref(request)):
                        break
                    time.sleep(.05)
                assert request[5] == win and request[6] == atom('XdndSelection')
                uris = ('\r\n'.join(p.as_uri() for p in paths) + '\r\n').encode()
                x11.XChangeProperty(display, win, request[8], request[7], 8, 0, uris, len(uris))
                reply = (c.c_long * 24)()
                reply[0], reply[3] = 31, display.value  # SelectionNotify
                reply[4:9] = request[5:10]
                x11.XSendEvent(display, win, 0, 0, c.byref(reply))
                flush()
                message('XdndDrop')
                x11.XDestroyWindow(display, source)
                flush()
            with start(first) as app:
                key('x')
                # The secondary invocation must leave the command palette intact.
                combo('p')
                send('', 'missing.txt', folder.name, last.name, last.name)
                special(esc)
                time.sleep(.6)
                key('a')
                key('s', True)
                assert last.read_bytes() == b'a' + original, last.read_bytes()
                assert first.read_bytes() == nested.read_bytes() == original
                send(first.name)
                key('b')
                key('s', True)
                assert first.read_bytes() == b'xb' + original, first.read_bytes()
                send()
                assert app.poll() is None
                request_close(window_id('プレビュー版'))
                assert app.wait(timeout=6) == 0
            rows = records()
            assert len(rows) == 4, len(rows)
            roots = rows[0]['layout']['workspace']['tree']['roots']
            assert len(roots) == 1 and os.fsdecode(bytes(roots[0][0]['Unix'])) == str(folder)
            assert not (state / 'open-v1' / 'nisaba.json').exists()
            with start() as app:
                key('c')
                key('s', True)
                assert first.read_bytes() == b'xbc' + original
                drop(window_id('プレビュー版'), root / 'missing', folder, last)
                key('d')
                key('s', True)
                assert last.read_bytes() == b'ad' + original, last.read_bytes()
                combo('n')
                focus('別窓')
                drop(window_id('別窓'), folder, root / 'absent', nested)
                key('e')
                key('s', True)
                assert nested.read_bytes() == b'e' + original, nested.read_bytes()
                assert first.read_bytes() == b'xbc' + original
            print('Batch handoff, deferred open, dirty tab, folder, restart and both Xdnd targets OK', flush=True)
        return

    if os.environ.get('NISABA_TEST_DISPLAY_ONLY'):
        # Change only this private server's workspace. A WM would normally
        # publish this property when the usable desktop changes.
        xroot = x11.XDefaultRootWindow(display)
        prop = x11.XInternAtom(display, b'_NET_WORKAREA', 0)
        cardinal = x11.XInternAtom(display, b'CARDINAL', 0)
        def work(x, y, width, height):
            data = (c.c_ulong * 4)(x, y, width, height)
            x11.XChangeProperty(display, xroot, prop, cardinal, 32, 0, data, 4)
            flush()
        def bounds(win):
            root = c.c_ulong()
            fields = [c.c_int() for _ in range(6)]
            assert x11.XGetGeometry(display, win, c.byref(root), *(c.byref(x) for x in fields))
            return tuple(x.value for x in fields[:4])
        def wait_for(condition):
            for _ in range(60):
                if condition():
                    return
                time.sleep(.1)
            raise AssertionError((bounds(main), bounds(child)))
        with TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / 'display-test.txt'
            original = '麦\r\n穂'.encode()
            path.write_bytes(original)
            journal = root / 'recovery' / 'session.v1'
            env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                       NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
            env.pop('GPUI_X11_SCALE_FACTOR', None)
            def dpi(value):
                setting = ('Xft.dpi: %d\n' % value).encode()
                x11.XChangeProperty(display, xroot, x11.XInternAtom(display, b'RESOURCE_MANAGER', 0),
                                    x11.XInternAtom(display, b'STRING', 0), 8, 0, setting, len(setting))
                flush()
            dpi(96)
            with start(path) as app:
                combo('n')
                focus('別窓')
                main = window_id('プレビュー版')
                child = window_id('別窓')
                key('a')
                time.sleep(.7)
                # Leave space for both title bars after the contraction.
                x11.XResizeWindow(display, child, 640, 400)
                flush()
                time.sleep(.6)
                work(89, 64, 800, 510)
                wait_for(lambda: bounds(main) == (89, 64, 800, 510) and
                         bounds(child)[2:] == (640, 400) and
                         89 <= bounds(child)[0] <= 249 and 64 <= bounds(child)[1] <= 174)
                assert bounds(main)[:2] != bounds(child)[:2]
                key('b')
                # Moving the whole work area preserves the relative origin.
                child_before = bounds(child)
                work(0, 0, 1160, 780)
                wait_for(lambda: bounds(main) == (0, 0, 800, 510) and
                         bounds(child) == (child_before[0]-89, child_before[1]-64, 640, 400))
                x11.XMoveWindow(display, child, -1500, -100)
                flush()
                wait_for(lambda: bounds(child)[0] >= 0 and bounds(child)[1] >= 0)
                key('c')
                time.sleep(.8)
                assert app.poll() is None
                assert path.read_bytes() == original
                saved = bounds(child)
                focus('プレビュー版')
                request_close(main)
                time.sleep(.35)
                x, y, _, _ = bounds(main)
                click(x + 323, y + 20)
                assert app.wait(timeout=6) == 0
            tab = records()[2][1]
            assert tab['document']['body']['Captured']['text'].encode() == b'abc' + original
            place = tab['view']['extra']['window']['placement']['normal']
            assert (place['origin']['x'], place['origin']['y']) == saved[:2], (place, saved)
            assert json.loads((root / 'window.json').read_text())['normal']['size']['width'] == 800
            with start() as app:
                main, child = window_id('プレビュー版'), window_id('別窓')
                assert bounds(main) == (0, 0, 800, 510) and bounds(child) == saved, (bounds(main), bounds(child), saved, (root/'window.json').read_text())
                focus('別窓')
                key('s', True)
                assert path.read_bytes() == b'abc' + original
                # A live DPI change resizes existing windows without closing them.
                dpi(120)
                wait_for(lambda: bounds(main)[2:] == (1000, 638) and bounds(child)[2:] == (800, 500))
                dpi(96)
                wait_for(lambda: bounds(main)[2:] == (800, 510) and bounds(child) == saved)
                print('Live Xft.dpi 96 -> 120 -> 96 OK', flush=True)
                # RandR 1.5 lets this Xvfb server represent two side-by-side
                # monitors. Attach the right one, drag a window there and
                # disconnect it again with an unsaved edit still in focus.
                randr = c.CDLL('libXrandr.so.2')
                class Monitor(c.Structure):
                    _fields_ = [('name', c.c_ulong),
                                *[(n, c.c_int) for n in 'primary automatic count x y w h mmw mmh'.split()],
                                ('outputs', c.POINTER(c.c_ulong))]
                randr.XRRGetMonitors.restype = c.POINTER(Monitor)
                initial = randr.XRRGetMonitors(display, xroot, 1, c.byref(c.c_int()))
                assert initial and initial[0].count == 1
                left = x11.XInternAtom(display, b'LEFT', 0)
                right = x11.XInternAtom(display, b'RIGHT', 0)
                first = Monitor(left, 1, 0, 1, 0, 0, 580, 780, 140, 198, initial[0].outputs)
                second = Monitor(right, 0, 0, 0, 580, 0, 580, 780, 140, 198, None)
                randr.XRRSetMonitor(display, xroot, c.byref(first))
                randr.XRRSetMonitor(display, xroot, c.byref(second))
                flush()
                randr.XRRFreeMonitors(initial)
                wait_for(lambda: bounds(main)[2] == 580 and bounds(child)[2] == 580)
                x11.XMoveWindow(display, child, 580, 80)
                flush()
                time.sleep(.6)
                assert bounds(child) == (580, 80, 580, 400), bounds(child)
                key('d')
                randr.XRRDeleteMonitor(display, xroot, right)
                flush()
                wait_for(lambda: bounds(child) == (0, 80, 580, 400))
                assert path.read_bytes() == b'abc' + original
                key('e')
                key('s', True)
                assert path.read_bytes() == b'abcde' + original
                randr.XRRSetMonitor(display, xroot, c.byref(second))
                flush()
                time.sleep(1.5)
                x11.XMoveWindow(display, child, 580, 80)
                flush()
                time.sleep(.7)
                key('f')
                dpi(120)
                wait_for(lambda: bounds(child) == (580, 100, 580, 500))
                time.sleep(.6)
                focus('プレビュー版')
                request_close(main)
                time.sleep(.35)
                x, y, _, _ = bounds(main)
                click(x + 323, y + 20)
                assert app.wait(timeout=6) == 0
            placement = records()[2][1]['view']['extra']['window']['placement']
            assert placement['display'] == 'x11:RIGHT', placement
            assert placement['scale'] == 1.25 and placement['normal']['origin']['y'] == 80, placement
            assert placement['normal']['size']['height'] == 400, placement
            # Swap positions while the application is closed.
            randr.XRRDeleteMonitor(display, xroot, right)
            randr.XRRDeleteMonitor(display, xroot, left)
            flush()
            initial = randr.XRRGetMonitors(display, xroot, 1, c.byref(c.c_int()))
            assert initial and initial[0].count == 1
            first.x, first.outputs = 580, initial[0].outputs
            second.x = 0
            randr.XRRSetMonitor(display, xroot, c.byref(first))
            randr.XRRSetMonitor(display, xroot, c.byref(second))
            flush()
            randr.XRRFreeMonitors(initial)
            # GPUI reads the X11 scale at startup. The logical y and height
            # stay 80 and 400, the width must fit 580 physical pixels.
            dpi(120)
            with start() as app:
                main, child = window_id('プレビュー版'), window_id('別窓')
                wait_for(lambda: bounds(main)[0] == 580 and bounds(child) == (0, 100, 580, 500))
                focus('別窓')
                key('s', True)
                assert path.read_bytes() == b'abcdef' + original
            print('RandR two monitors, detached edit, disconnect and swapped restart OK', flush=True)
            print('Live work-area contraction, expansion, off-screen rescue, focus, edits and restart OK', flush=True)
        return

    # Opt in with sibling development binaries. Both apps use only this
    # temporary profile and a private process group on the Xvfb display.
    if os.environ.get('NISABA_TEST_WINDOW_SEERE'):
        import signal
        assert Path(sys.argv[1]).resolve().with_name('seere').is_file()
        with TemporaryDirectory() as directory:
            root = Path(directory)
            state = root / 'state'
            state.mkdir()
            (state / 'display.json').write_text(json.dumps(dict(
                version=1, margin='chars', ruler='column', guide=0,
                visible=False, marks=['space'], options=dict(header=True))))
            (root / 'seere-settings').mkdir()
            (root / 'seere-settings' / 'language').write_text('ja')
            env = dict(os.environ, NISABA_SEERE_DIR=directory, NISABA_STATE_DIR=str(state),
                       XDG_CONFIG_HOME=directory, XDG_RUNTIME_DIR=directory)
            doc = root / '明細 ＆ テスト.csv'
            text = 'code,title,note\r\n00123,"秋, ""風""\r\n続き",\n00124,星,末尾'
            doc.write_bytes(text.encode())
            app = subprocess.Popen([sys.argv[1], doc], env=env, start_new_session=True)
            try:
                focus('プレビュー版')
                combo('n')
                focus('別窓')
                special(0xff57, (ctrl,))
                for _ in range(4):
                    special(0xff51)
                command('seere.open')
                for _ in range(60):
                    if window_id('seere'):
                        break
                    time.sleep(.2)
                focus('seere')
                time.sleep(1)
                click(456, 312)  # physical line 4, column 3
                click(482, 22)
                click(523, 55)
                time.sleep(1)
                focus('別窓')
                key('z')
                key('s', True)
                assert doc.read_bytes() == text.replace('末尾', 'z').encode()
                key('x')
                command('seere.open')
                special(esc)
                assert doc.read_bytes() == text.replace('末尾', 'z').encode()
                command('seere.open')
                special(enter)
                time.sleep(.6)
                assert doc.read_bytes() == text.replace('末尾', 'zx').encode()
                print('Detached seere position, return, cancellation and save OK', flush=True)
            finally:
                if app.poll() is None:
                    os.killpg(app.pid, signal.SIGTERM)
                app.wait(timeout=5)
        return

    if recovery_only or not (formats_only or tools_only or actions_only):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / 'shared.txt'
            original = '麦\r\n穂\n末尾'
            path.write_bytes(original.encode())
            journal = root / 'recovery' / 'session.v1'
            env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                       NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')

            def check_snapshot(expected, memo, clean=False):
                # A prior checkpoint may exist while the debounced write is pending.
                data = []
                for _ in range(80):
                    if journal.exists():
                        data = records()
                        if len(data) == 4:
                            header, _, (_, shared), (_, note) = data
                            bodies = [t['document']['body'] for t in (shared, note)]
                            if all(isinstance(b, dict) and 'Captured' in b for b in bodies):
                                captured = [b['Captured'] for b in bodies]
                                if [b['text'] for b in captured] == [expected, memo]:
                                    break
                    time.sleep(.1)
                else:
                    raise AssertionError(data)
                assert header['clean_exit'] == clean and header['count'] == 3, header
                assert all(b['dirty'] for b in captured), captured
                extra = shared['view']['extra']
                first = extra['window']
                second, = extra['others']
                local = note['view']['extra']
                assert local['hidden'] and not local.get('others'), local
                pinned = local['window']['member']
                assert pinned['pinned'] and pinned['order'] == 0 and pinned['active']
                assert pinned['id'] == first['member']['id'] != second['member']['id']
                assert first['member']['order'] == 1 and not first['member']['active']
                assert second['member']['order'] == 0 and second['member']['active']
                assert local['window']['placement'] and second['placement']
                layout = header['layout']
                assert layout.get('front') == (None if clean else second['member']['id']), layout
                assert not layout['workspace']['sidebar'] and pinned['workspace']['sidebar']
                assert layout['windows'][pinned['id']]['workspace'] == pinned['workspace']
                assert layout['windows'][second['member']['id']]['placement'] == second['placement']
                return shared

            with start(path):
                combo('n')
                focus('shared.txt')
                key('p')
                key('n', True)
                key('q')
                key('p', True)  # pin a scratch tab that exists only in the first child
                key('b', True)  # only this child's sidebar is visible
                focus('プレビュー版')
                combo('n')
                focus('shared.txt')
                special(0xff57, (ctrl,))
                key('x')
                check_snapshot('p' + original + 'x', 'q')
                # Leaving start() kills the process without closing any window.
            assert path.read_bytes() == original.encode()
            # With no window manager, inspect the activation request itself.
            xroot = x11.XDefaultRootWindow(display)
            activate = x11.XInternAtom(display, b'_NET_ACTIVE_WINDOW', 0)
            x11.XSelectInput(display, xroot, 1 << 19)  # SubstructureNotifyMask
            flush()
            with start():
                x11.XSelectInput(display, xroot, 0)
                event = (c.c_long * 24)()
                requested = []
                while x11.XCheckTypedEvent(display, 33, c.byref(event)):  # ClientMessage
                    if event[5] == activate:
                        requested.append(event[4])
                assert window_id('shared.txt') in requested, requested
                focus('新規メモ')
                key('r')
                focus('shared.txt')
                key('y')
                shared = check_snapshot('p' + original + 'xy', 'qr')
                assert shared['document']['origin'] is not None, shared
            assert path.read_bytes() == original.encode()
            path.write_bytes(b'external')
            with start() as app:
                focus('救出・shared.txt')
                key('z')
                focus('新規メモ')
                key('s')
                quit_main(app, True)
            rescued = check_snapshot('p' + original + 'xyz', 'qrs', clean=True)
            assert rescued['document']['origin'] is None and rescued['view']['rescued'] == path.name
            assert path.read_bytes() == b'external'

            # Damage just the active scratch tab that carries the first
            # child's sidebar. Its remaining tab must inherit the backup.
            lines = journal.read_bytes().splitlines(keepends=True)
            lines[-1] = b'!' + lines[-1][1:]
            journal.write_bytes(b''.join(lines))
            with start() as app:
                quit_main(app, True)
            backup, = journal.parent.glob('damaged-*.v1')
            assert backup.read_bytes() == lines[-1]
            header, _, (_, kept) = records()
            assert header['clean_exit'] and kept['document'] == rescued['document']
            extra = kept['view']['extra']
            remaining = [extra['window'], *extra['others']]
            assert [slot['member']['workspace']['sidebar'] for slot in remaining] == [True, False]
            assert all(slot['member']['active'] and slot['placement'] for slot in remaining)
            assert path.read_bytes() == b'external'
            print('Three-window crash, focus, shared edits, pinned memo, external rescue and isolated damage OK', flush=True)
    if recovery_only:
        # A manual checkpoint must include hidden tabs without saving the
        # externally changed original. The final click selects the private note.
        with TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / '明細.txt'
            path.write_bytes('麦の穂'.encode())
            journal = root / 'recovery' / 'session.v1'
            env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                       NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
            with start(path):
                combo('n')
                focus('別窓')
                key('p')
                key('n', True)
                key('q')
                time.sleep(2.8)
                assert records()[3][1]['document']['body']['Captured']['text'] == 'q'
            path.write_bytes(b'external')
            with start() as app:
                command('recovery')
                time.sleep(.6)
                stamp = journal.stat().st_mtime_ns
                click(700, 584)  # 今すぐ記録
                time.sleep(.6)
                assert journal.stat().st_mtime_ns > stamp
                assert (root / 'window.json').is_file()
                assert records()[2][1]['document']['origin'] is None
                click(499, 461)
                focus('新規メモ')
                key('x')
                quit_main(app, True)
            assert records()[3][1]['document']['body']['Captured']['text'] == 'qx'
            assert path.read_bytes() == b'external'
            print('Recovery panel, explicit checkpoint and detached note OK', flush=True)
        return

    if not formats_only and not tools_only:
        def name(value):
            key('a', True)
            type_word(value)
            special(enter)
            time.sleep(.4)

        with TemporaryDirectory() as directory:
            root = Path(directory)
            folder = root / 'notes'
            folder.mkdir()
            a, b, c_path, created = (folder / n for n in ('a.txt', 'b.txt', 'c.txt', 'new.txt'))
            original = b'one\r\ntwo'
            a.write_bytes(original)
            b.write_bytes(b'other')
            state = root / 'state'
            state.mkdir()
            # A disabled palette entry can leave the palette itself open.
            # Direct shortcuts let us test that the seere dialogs block close.
            (state / 'keymap.json').write_text(json.dumps(dict(version=1, bindings=[
                dict(id='seere.open', keys=['F9']),
                dict(id='seere.selection', keys=['F10']),
            ])))
            journal = state / 'recovery' / 'session.v1'
            env = dict(os.environ, NISABA_STATE_DIR=str(state), XDG_RUNTIME_DIR=directory,
                       NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1', XDG_DATA_HOME=str(root / 'data'))
            with start(folder, a) as app:
                combo('n')
                focus('別窓')
                key('x')
                special(0xffc6)  # F9
                request_close(window_id('別窓'))
                assert window_id('別窓'), 'seere confirmation should block closing the window'
                special(esc)
                key('a', True)
                special(0xffc7)  # F10
                request_close(window_id('別窓'))
                assert window_id('別窓'), 'selection transfer must be confirmed'
                special(esc)
                assert a.read_bytes() == original

                click(276, 277)  # file menu on a.txt
                click(542, 439)  # rename
                name('b.txt')  # collision, keep editing the name
                assert a.read_bytes() == original and b.read_bytes() == b'other'
                name('c.txt')
                assert not a.exists() and c_path.read_bytes() == original
                assert window_id('c.txt')
                focus('プレビュー版')
                key('s', True)
                assert c_path.read_bytes() == b'x' + original and not a.exists()

                focus('別窓')
                click(228, 248)  # folder menu
                click(489, 439)  # new file
                name('new.txt')
                assert created.read_bytes() == b'' and window_id('new.txt')
                key('n')
                key('s', True)
                assert created.read_bytes() == b'n'
                focus('プレビュー版')
                special(0xff57, (ctrl,))
                key('m')
                key('s', True)
                assert c_path.read_bytes() == b'x' + original + b'm'
                assert created.read_bytes() == b'n' and b.read_bytes() == b'other'
                quit_main(app)
            header, _, shared, local = records()
            assert header['active'] == 1 and header['clean_exit']
            assert not shared[1]['view']['extra'].get('hidden', False)
            assert local[1]['view']['extra']['hidden']
            with start() as app:
                focus('new.txt')
                special(0xff57, (ctrl,))
                key('v')
                key('s', True)
                assert created.read_bytes() == b'nv' and not a.exists()
                quit_main(app)
            print('Detached seere cancellation, file creation, collision, rename, shared save and recovery OK', flush=True)

        with TemporaryDirectory() as directory:
            root = Path(directory)
            doc = root / 'note.json'
            state = root / 'state'
            saved = state / 'display.json'
            export = root / 'portable.json'
            destination = root / 'destination.txt'
            destination.write_text(str(export))
            raw = b'{"n":1.00}'
            pretty = b'{\n    "n": 1.00\n}'
            doc.write_bytes(raw)
            env = dict(os.environ, NISABA_STATE_DIR=str(state), XDG_RUNTIME_DIR=directory,
                       NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
            with start(destination, doc) as app:
                special(0xff09, (ctrl, 0xffe1))  # copy a temporary path for both transfers
                key('a', True)
                key('c', True)
                special(0xff09, (ctrl,))
                combo('n')
                focus('別窓')
                command('preferences')
                type_word('indent')
                special(enter)
                special(0xff54)  # two to four spaces
                special(enter)
                assert json.loads(saved.read_bytes())['options']['indent'] == 4
                click(300, 644)  # export
                key('v', True)
                special(enter)
                entries = json.loads(export.read_bytes())['settings']
                assert any(e['id'] == 'indent' and e['value'] == 4 for e in entries)
                assert directory not in export.read_text()
                click(855, 644)  # reset to defaults
                special(enter)
                defaults = saved.read_bytes()
                assert 'options' not in json.loads(defaults)
                for accept in (False, True):
                    click(210, 630 if accept else 644)  # import after cancel clears the status line
                    key('v', True)
                    special(enter)
                    assert saved.read_bytes() == defaults
                    special(enter if accept else esc)
                    if not accept:
                        assert saved.read_bytes() == defaults
                special(esc)
                assert json.loads(saved.read_bytes())['options']['indent'] == 4
                assert doc.read_bytes() == raw
                focus('プレビュー版')
                command('json.format')
                key('s', True)
                assert doc.read_bytes() == pretty, doc.read_bytes()
                undo_save()
                assert doc.read_bytes() == raw
                quit_main(app)
            with start() as app:
                focus('別窓')
                command('json.format')
                key('s', True)
                assert doc.read_bytes() == pretty, doc.read_bytes()
                quit_main(app)
            print('Detached preferences, export, reset, import preview, cancellation, main-window effect and restart OK', flush=True)
    if actions_only:
        return

    if not formats_only:
        tab, record, play = 0xff09, 0xffc3, 0xffc4

        original = '\ufeffalpha\r\nbeta\r\n日本語'
        with detached('別窓の検索.txt', original) as check:
            key('h', True)
            key('a')
            special(tab)
            key('x')
            time.sleep(.3)
            click(1006, 253)  # confirm Replace All in this window
            click(1006, 253)
            special(esc)
            key('s', True)
            check(original.replace('a', 'x'))
            focus('プレビュー版')
            undo_save()
            check(original)
            focus('別窓')
            key('f', True)
            key('b')
            special(enter)
            time.sleep(.3)
            special(esc)
            key('v')
            key('s', True)
            check(original.replace('b', 'v'))
            command('edit.undo')
            key('s', True)
            check(original)

        prefix = '\ufeff' + '000123456789\r\n' * 690000
        with detached('別窓の末尾検索.txt', prefix + 'tail') as check:
            key('f', True)
            type_word('tail')
            special(enter)
            time.sleep(.8)
            special(esc)
            key('v')
            key('s', True)
            check(prefix + 'v')

        with detached('別窓の記録.txt', 'abc') as check:
            special(record)
            key('x')
            special(0xff53)  # right
            request_close(window_id('別窓'))
            assert window_id('別窓'), 'closing while recording must preserve the macro'
            special(record)
            request_close(window_id('別窓'))
            assert window_id('別窓'), 'closing must preserve an unsaved recording'
            type_word('stamp')
            special(enter)
            special(play)
            key('s', True)
            check('xaxbc')
            combo('j')
            switch()
            command('stamp')  # promote the other pane's cursor into the tool pane
            key('s', True)
            check('xaxbxc')
            focus('プレビュー版')
            undo_save()
            check('xaxbc')
            special(0xff50, (ctrl,))
            command('stamp')  # saved in another window during this session
            key('s', True)
            check('xxaxbc')
            focus('別窓')
            command('keyboard')
            type_word('stamp')
            special(enter)
            key('1', True)
            special(enter)
            special(esc)
            key('f', True)
            key('1', True)  # a macro shortcut must not edit the source from the search field
            special(esc)
            key('s', True)
            check('xxaxbc')
            focus('プレビュー版')
            special(0xff50, (ctrl,))
            key('1', True)  # assigned in the other window
            key('s', True)
            check('xxxaxbc')

        with TemporaryDirectory() as directory:
            root = Path(directory)
            main, shared, target = (root / name for name in ('main.txt', 'shared.txt', 'target.txt'))
            main.write_bytes(b'zeta')  # must be absent from a different window's all-tabs scope
            shared.write_bytes(b'source')
            target.write_bytes(b'target')
            journal = root / 'state' / 'recovery' / 'session.v1'
            env = dict(os.environ, NISABA_STATE_DIR=str(root / 'state'), XDG_RUNTIME_DIR=directory,
                       NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
            with start(main, shared) as app:
                combo('n')
                focus('別窓')
                key('n', True)
                type_word('zap')
                special(tab, (ctrl,))
                assert window_id('shared.txt')
                key('f', True)
                key('z')
                click(255, 253)  # all tabs in this window, including the unsaved scratch tab
                time.sleep(.3)
                special(enter)
                time.sleep(.3)
                assert window_id('新規メモ'), 'all-tabs search selected the wrong document'
                special(esc)
                key('q')
                special(tab, (ctrl,))
                assert window_id('shared.txt')
                combo('f')
                key('g')
                special(enter)
                time.sleep(.4)
                target.write_bytes(b'new\r\ntarget')
                click(235, 684)  # stale Grep result must not open
                assert window_id('shared.txt'), 'the file changed on disk'
                special(esc)
                combo('f')
                key('g')
                special(enter)
                time.sleep(.4)
                click(235, 684)
                time.sleep(.4)
                assert window_id('target.txt'), 'Grep must open results in the requesting window'
                special(esc)
                key('j')
                key('s', True)
                assert target.read_bytes() == b'new\r\ntarjet', target.read_bytes()
                assert main.read_bytes() == b'zeta' and shared.read_bytes() == b'source'
                quit_main(app, True)
            header, _, _, shared_tab, note, result = records()
            assert header['active'] == 2, header
            assert note[1]['document']['body']['Captured']['text'] == 'qap', note
            group = shared_tab[1]['view']['extra']['window']['member']['id']
            for entry in (note, result):
                extra = entry[1]['view']['extra']
                assert extra['hidden'] and extra['window']['member']['id'] == group, extra
            assert result[1]['view']['extra']['window']['member']['active']
            print('Detached search, replace, macro, palette, local tabs and Grep OK', flush=True)
    if tools_only:
        return

    note = '\ufeff# 定例会\r\n\r\n- [ ] 修正\n説明  \n続き'
    with detached('議事録.md', note) as check:
        click(585, 340)  # Check the task in the live preview.
        key('s', True)
        check(note.replace('[ ]', '[x]'))
        focus('プレビュー版')
        undo_save()
        check(note)
        focus('別窓')
        key('y', True)
        key('s', True)
        check(note.replace('[ ]', '[x]'))

    data = '\ufeff{"price":1.00,"code":"00123","n":null,"n":false}\r\n'
    with detached('値.json', data) as check:
        click(825, 349)  # price
        special(enter)
        key('x')
        special(enter, (ctrl,))  # invalid number, stay in the field
        request_close(window_id('別窓'))
        assert window_id('別窓'), 'the draft must survive a close request'
        check(data)
        key('a', True)
        key('8')
        special(enter, (ctrl,))
        key('s', True)
        check(data.replace('1.00', '8'))
        undo_save()
        check(data)

    for ext, sep in [('csv', ','), ('tsv', '\t')]:
        source = '\ufeffa,b,c\r\nx\n1,,3'.replace(',', sep)
        with detached('欠損.' + ext, source) as check:
            click(953, 279)  # missing C2
            special(enter)
            key('p')
            special(0xff1b)  # no separators after cancellation
            key('s', True)
            check(source)
            click(953, 279)
            special(enter)
            key('q')
            special(enter, (ctrl,))
            key('s', True)
            check(source.replace('x', 'x' + sep * 2 + 'q'))
            undo_save()
            check(source)

    with TemporaryDirectory() as directory:
        root = Path(directory)
        path = root / '作業.txt'
        path.write_bytes(b'a,b\r\nx,y')
        journal = root / 'recovery' / 'session.v1'
        env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                   NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
        with start(path) as app:
            command('view.text')  # explicitly keep the main window in text mode
            combo('n')
            focus('別窓')
            command("view.csv")  # CSV in this window only
            combo('j')
            switch()
            special(0xff57, (ctrl,))
            key('z')
            switch()
            key('p')
            combo('k')
            quit_main(app, True)
        saved = records()[2][1]['view']
        assert saved['mode'] == 'Text', saved
        window = saved['extra']['window']
        assert window['format']['mode'] == 'Csv', window
        split = window['member']['split']
        assert split['below'] and split['cursor']['head'] == len(b'pa,b\r\nx,yz'), split
        assert window['cursor']['head'] == 1 and path.read_bytes() == b'a,b\r\nx,y'
        with start() as app:
            focus('別窓')
            switch()
            key('t')
            key('s', True)
            assert path.read_bytes() == b'pa,b\r\nx,yzt', path.read_bytes()
            key('w', True)  # Close the split only.
            assert window_id('別窓')
            click(830, 279)  # restored CSV, second field on the second row
            special(enter)
            key('r')
            special(enter, (ctrl,))
            key('s', True)
            assert path.read_bytes() == b'pa,b\r\nx,r', path.read_bytes()
            quit_main(app)
        print('Detached formats, split, shared history and restoration OK', flush=True)

    with detached('比較.md', note) as check:
        click(894, 130)  # preview only
        combo('j')
        key('n', True)  # new tab on the left, Markdown source stays on the right
        switch()
        special(0xff57, (ctrl,))
        key('x')
        key('s', True)
        check(note + 'x')
        switch()
        key('w', True)  # close scratch, return to the preview tab
        combo('u')
        undo_save()
        check(note)
    if os.environ.get('NISABA_TEST_WINDOW_STREAM'):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / '追読.csv'
            journal = root / 'recovery' / 'session.v1'
            env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                       NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
            prefix = b'\xef\xbb\xbfa,b,c\r\nx\r\n1,,3\r\n'
            block = b'1111,2222,3333\r\n' * 62500
            with path.open('wb') as out:
                out.write(prefix)
                for _ in range(240):
                    out.write(block)
            original = path.stat().st_ino
            app = subprocess.Popen([sys.argv[1], path], env=env)
            try:
                time.sleep(.7)
                click(77, 183)  # pause
                combo('n')
                focus('別窓')
                click(104, 215)  # resume
                click(942, 321)  # missing C2
                time.sleep(.4)  # let additional chunks arrive
                special(enter)
                key('z')
                time.sleep(2.6)
                pending = records()[2][1]['document']['body']['Stream']
                assert pending['consumed'] < pending['total'] and not pending.get('patches'), pending
                assert path.stat().st_ino == original
                special(enter, (ctrl,))
                for _ in range(300):
                    time.sleep(.2)
                    assert app.poll() is None
                    stream = records()[2][1]['document']['body']['Stream']
                    if stream['consumed'] == stream['total']:
                        break
                assert stream['patches'] == [[{'start': 8, 'end': 8}, ',,z']], stream
                key('s', True)
                for _ in range(300):
                    if path.stat().st_ino != original:
                        break
                    time.sleep(.2)
                with path.open('rb') as saved:
                    assert saved.read(len(prefix) + 3) == prefix.replace(b'x', b'x,,z')
                    for i in range(240):
                        assert saved.read(len(block)) == block, i
                    assert not saved.read()
                print('Detached streamed CSV, pending draft, apply and full byte comparison OK', flush=True)
            finally:
                if app.poll() is None:
                    app.kill()
                app.wait(timeout=5)
    if formats_only:
        return

    with TemporaryDirectory() as directory:
        root = Path(directory)
        first = root / 'a.txt'
        second = root / 'b.txt'
        first.write_bytes(b'one\r\ntwo')
        second.write_bytes(b'other')
        journal = root / 'recovery' / 'session.v1'
        env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                   NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')

        def verify(expected):
            key('s', True)
            assert first.read_bytes() == expected, first.read_bytes()
            assert second.read_bytes() == b'other', second.read_bytes()

        with start(second, first) as app:
            combo('j')
            switch()
            special(0xff57, (0xffe3,))
            key('x')
            switch()
            key('y')
            verify(b'yone\r\ntwox')
            switch()
            key('z', True)
            verify(b'one\r\ntwox')
            switch()
            combo('z')
            verify(b'yone\r\ntwox')
            xt.XTestFakeMotionEvent(display, -1, 584, 360, 0)
            flush()
            xt.XTestFakeButtonEvent(display, 1, 1, 0)
            flush()
            for x in (596, 628, 665, 692):
                xt.XTestFakeMotionEvent(display, -1, x, 360, 0)
                flush()
            xt.XTestFakeButtonEvent(display, 1, 0, 0)
            flush()
            combo('k')  # rotate, preserving the dragged ratio
            special(0xff09, (0xffe3, 0xffe1))  # b is active in main
            switch()
            special(0xff57, (0xffe3,))
            key('z')
            verify(b'yone\r\ntwoxz')
            combo('p')
            for letter in 'edit.undo':
                key(letter)
            special(0xff0d)
            verify(b'yone\r\ntwox')
            combo('n')  # focused a, not active b
            focus('別窓')
            special(0xff50, (0xffe3,))
            key('q')
            verify(b'qyone\r\ntwox')
            key('w', True)
            assert not window_id('別窓')
            focus('プレビュー版')
            key('z', True)
            special(0xff57, (0xffe3,))
            verify(b'yone\r\ntwox')
            combo('n')
            focus('別窓')
            special(0xff50, (0xffe3,))
            key('u')
            focus('プレビュー版')
            # Close the main window even when the auxiliary is still open.
            request_close(window_id('プレビュー版'))
            click(353, 55)  # keep work and quit
            assert app.wait(timeout=6) == 0

        data = records()
        assert len(data) == 4 and data[0]['clean_exit']
        assert data[0]['active'] == 1, data[0]
        extra = data[3][1]['view']['extra']
        print('Saved panes', extra)
        assert extra['split']['below'] and extra['split']['percent'] == 60
        assert extra['split']['focused'] and extra['split']['cursor']['head'] == len(b'uyone\r\ntwox')
        assert extra['window']['cursor']['head'] == 1 and extra['window']['placement']
        assert first.read_bytes() == b'yone\r\ntwox'
        with start() as app:
            focus('別窓')
            key('i')
            verify(b'uiyone\r\ntwox')
            focus('プレビュー版')
            key('r')
            verify(b'uiyone\r\ntwoxr')
            combo('u')
            key('b')
            key('s', True)
            assert second.read_bytes() == b'bother'
            combo('n')
            focus('b.txt')
            assert window_id('a.txt') and window_id('b.txt')
            key('w', True)
            focus('プレビュー版')
            assert window_id('a.txt') and not window_id('b.txt')
            request_close(window_id('プレビュー版'))
            assert app.wait(timeout=6) == 0
        print('Split, auxiliary window and shared recovery OK')

    with TemporaryDirectory() as directory:
        root = Path(directory)
        folder = root / 'notes'
        folder.mkdir()
        a, b = folder / 'a.txt', folder / 'b.txt'
        a.write_bytes(b'one')
        b.write_bytes(b'two')
        journal = root / 'recovery' / 'session.v1'
        env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                   NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
        with start(folder, a) as app:
            combo('n')
            focus('別窓')
            click(136, 306)  # b in the window's own folder tree
            assert window_id('b.txt'), 'Folder click did not open b'
            key('p', True)
            key('x')
            key('s', True)
            assert b.read_bytes() == b'xtwo'
            key('b', True)  # hide the secondary tree only
            focus('プレビュー版')
            key('y')
            key('s', True)
            assert a.read_bytes() == b'yone'
            key('w', True)  # a remains in the secondary strip
            combo('t')  # reopen in main without taking it out of the child
            key('w', True)
            focus('b.txt')
            special(0xff09, (0xffe3,))
            assert window_id('a.txt')
            special(0xff57, (0xffe3,))
            key('v')
            quit_main(app, True)
        data = records()
        assert data[0]['count'] == 3 and data[0]['active'] == 0, data[0]
        assert data[1][1]['workspace']['sidebar']
        ax, bx = [row[1]['view']['extra'] for row in data[2:]]
        assert ax['hidden'] and bx['hidden']
        am, bm = ax['window']['member'], bx['window']['member']
        assert not am['workspace']['sidebar'] and am['active'] and am['order'] == 1
        assert bm['pinned'] and bm['order'] == 0 and not bm['active']
        assert a.read_bytes() == b'yone'
        with start() as app:
            focus('a.txt')
            key('r')
            key('s', True)
            assert a.read_bytes() == b'yonevr', a.read_bytes()
            key('w', True)
            assert window_id('b.txt')
            combo('t')  # reopen locally
            assert window_id('a.txt')
            key('n', True)
            key('u')
            key('w', True)  # last unsaved copy must be reachable in main
            quit_main(app, True)
        data = records()
        assert data[0]['count'] == 4 and data[0]['active'] == 0
        assert not data[-1][1]['view'].get('extra', {}).get('hidden', False)
        print('Independent window tree, pin, open, cycle, close, reopen and unsaved rescue OK', flush=True)

    with TemporaryDirectory() as directory:
        root = Path(directory)
        path = root / 'paged.txt'
        journal = root / 'recovery' / 'session.v1'
        env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory,
                   NISABA_SEERE_DIR=directory, NISABA_RECOVERY='1')
        bom = b'\xef\xbb\xbf'
        block = '12345 あいうえお\r\n'.encode() * 42000
        tail = '最終行'.encode()
        blocks = int(os.environ.get('NISABA_PANE_MB', 12))
        assert 10 <= blocks <= 1000
        with path.open('wb') as out:
            out.write(bom)
            for _ in range(blocks):
                out.write(block)
            out.write(tail)
        def check_bytes(prefix, suffix):
            for _ in range(450):
                if path.stat().st_size == len(bom + prefix + tail + suffix) + len(block)*blocks:
                    break
                time.sleep(.2)
            with path.open('rb') as saved:
                assert saved.read(len(bom+prefix)) == bom+prefix
                for n in range(blocks):
                    assert saved.read(len(block)) == block, n
                assert saved.read() == tail+suffix
        with start(path) as app:
            combo('j')
            switch()
            for _ in range(450):
                if journal.exists():
                    stream = records()[2][1]['document']['body']['Stream']
                    if stream['consumed'] == stream['total']:
                        break
                time.sleep(.2)
            else:
                raise AssertionError('stream did not complete')
            special(0xff57, (0xffe3,))  # end in the right pane
            key('z')
            switch()
            key('a')  # shifts the distant range
            switch()
            key('b')
            key('s', True)
            check_bytes(b'a', b'zb')
            combo('n')  # child must inherit right page
            focus('別窓')
            key('c')
            focus('プレビュー版')
            key('z', True)
            key('y', True)
            quit_main(app, True)
        data = records()
        v = data[2][1]['view']
        assert v['page']['start'] == 0 and v['extra']['split']['page']['start'] > 8*1024*1024
        assert v['extra']['window']['page']['start'] > 8*1024*1024
        assert journal.stat().st_size < 16384
        check_bytes(b'a', b'zb')
        with start() as app:
            focus('別窓')
            key('d')
            key('s', True)
            check_bytes(b'a', b'zbcd')
            special(0xff50, (0xffe3,))
            special(0xff56)  # next bounded page
            key('e')
            quit_main(app, True)
        view = records()[2][1]['view']
        assert 0 < view['extra']['window']['page']['start'] <= 65536
        assert view['extra']['split']['page']['start'] > 8*1024*1024
        print('Streamed split, shared history, window, restoration and byte comparison OK', path.stat().st_size, flush=True)


if any(os.environ.get('NISABA_TEST_'+name+'_ONLY') for name in ['RESIZE', 'SCROLL', 'VERTICAL', 'DETECT', 'LANGUAGE', 'PAGING']):
    panes_check()
    sys.exit(0)


if any(os.environ.get('NISABA_TEST_'+name+'_ONLY') for name in ['MENU', 'DISPLAY', 'OPEN', 'TAB_CLOSE']):
    panes_check()
    sys.exit(0)


if os.environ.get('NISABA_TEST_WINDOW_RECOVERY_ONLY'):
    panes_check(recovery_only=True)
    sys.exit(0)


if os.environ.get('NISABA_TEST_WINDOW_SEERE') or os.environ.get('NISABA_TEST_WINDOW_ACTIONS_ONLY'):
    panes_check(actions_only=True)
    sys.exit(0)


if os.environ.get('NISABA_TEST_WINDOW_TOOLS_ONLY'):
    panes_check(tools_only=True)
    sys.exit(0)


if os.environ.get('NISABA_TEST_WINDOW_FORMATS_ONLY'):
    panes_check(formats_only=True)
    sys.exit(0)


if os.environ.get('NISABA_TEST_PANES_ONLY'):
    panes_check()
    sys.exit(0)


if os.environ.get('NISABA_TEST_JSON_ONLY'):
    json_documents()
    sys.exit()


if os.environ.get('NISABA_TEST_MARKDOWN_ONLY'):
    markdown()
    sys.exit()


if os.environ.get('NISABA_TEST_LARGE'):
    large_document(int(os.environ['NISABA_TEST_LARGE']))
    virtual_table()


tsv = '\ufeff00123\t麦の歌\t\t12500\t\r\n00124\t星の記憶\t\t8300\t'
with document('検証.tsv', tsv) as check:
    # Switch to bytes, byte ruler and visible whitespace. Margin clicks
    # must keep the selection. Copy/paste must preserve raw tabs and CRLF.
    click(249, 730)
    click(287, 728)
    click(351, 727)
    key('a', True)
    click(90, 201)
    click(230, 178)
    key('c', True)
    key('x', True)
    key('v', True)
    key('s', True)
    check(tsv)
    special(0xff50, (0xffe3,))  # Return to column A after pasting at EOF
    click(810, 214)
    special(0xff0d)
    for ch in 'red':
        key(ch)
    click(153, 55)
    click(123, 98)
    check(tsv.replace('麦の歌', 'red'))
    undo_save()
    check(tsv)
    key('q')
    key('s', True)
    check(tsv.replace('麦の歌', '麦の歌q'))

def table_check():
    enter, end = 0xff0d, 0xff57
    source = '\ufeffa,b,c,d\r\nx\n1,,3,'
    with document('欠損.csv', source) as check:
        click(695, 215)
        key('c', True)
        click(1040, 247)  # Missing D2, not an existing empty cell
        key('v', True)
        key('x', True)
        special(ord('p'), (0xffe3,0xffe1))
        for ch in 'edit.paste':
            key(ch)
        special(enter)
        special(0xff1b)  # The palette must not route paste to the source
        special(enter)
        key('p')
        special(0xff1b)  # Cancel must not create any delimiters
        key('s', True)
        check(source)
        click(1050, 248)
        special(enter)
        key('p')
        special(enter,(0xffe3,))
        key('q')  # Only the newly added field is selected
        key('s', True)
        check(source.replace('x', 'x,,,q'))
        undo_save()
        check(source.replace('x', 'x,,,p'))
        undo_save()
        check(source)
        key('y', True)
        key('s', True)
        check(source.replace('x', 'x,,,p'))

    source = '\ufeffa,b,c\nx,"oops,2\nq,r,s'
    with document('引用.csv', source) as check:
        click(252, 55)
        click(315, 339)  # Quotes are now literal
        click(252, 55)
        click(315, 368)  # Header remains editable
        click(852, 245)
        special(enter)
        key(',')
        click(153, 55)  # Illegal delimiter must keep the editor open
        key('a', True)
        key('p')
        click(153, 55)
        click(252, 55)
        click(315, 339)
        key('s', True)
        check(source.replace('"oops', 'p'))
        undo_save()
        check(source)

    source = '\ufeff' + '\n'.join([','.join(['value'] * 19 + [str(i)]) for i in range(1600)])
    with document('縦横.csv', source) as check:
        special(end, (0xffe3,))
        time.sleep(.45)
        click(1030, 661)  # Last visible row and column
        special(enter)
        key('z')
        click(153, 55)
        key('s', True)
        check(source[:-4] + 'z')
        undo_save()
        check(source)


table_check()
if os.environ.get('NISABA_TEST_TABLE_ONLY'):
    sys.exit(0)

json_documents()

note = '\ufeff- [ ] 修正\r\n本文  \n続き'
with document('会議.md', note) as check:
    click(91, 180)
    key('s', True)
    check(note.replace('[ ]', '[x]'))
    undo_save()
    check(note)


panes_check()

def workspace_check():
    with TemporaryDirectory() as directory:
        root = Path(directory)
        first, second = root / '原稿 A', root / '原稿 B'
        for folder in (first, second):
            (folder / '12月').mkdir(parents=True)
            (folder / '12月' / 'note.txt').write_bytes(b'first' if folder == first else b'second')
        (first / '12月' / 'draft.txt').write_bytes(b'unrelated')
        state = root / 'state'
        journal = state / 'recovery' / 'session.v1'
        env = dict(os.environ, NISABA_STATE_DIR=str(state),
                   XDG_RUNTIME_DIR=directory, NISABA_RECOVERY='1')

        @contextmanager
        def start(*paths):
            app = subprocess.Popen([sys.argv[1], *paths], env=env)
            try:
                time.sleep(1.5)
                assert app.poll() is None, app.returncode
                yield app
            finally:
                if app.poll() is None:
                    app.kill()
                app.wait(timeout=5)

        def records():
            return [json.loads(line.split(b'\t', 1)[1]) for line in journal.read_bytes().splitlines()]

        with start(first, second, first) as app:
            click(85, 246)  # first / 12月
            click(115, 178)
            key('n')  # filter out draft.txt
            click(94, 273)
            key('a')
            key('s', True)
            assert (first / '12月' / 'note.txt').read_bytes() == b'afirst'
            assert (first / '12月' / 'draft.txt').read_bytes() == b'unrelated'
            key('p', True)
            click(220, 302)  # favorite second root, now first
            click(84, 244)
            click(104, 274)
            key('q')
            key('s', True)
            assert (second / '12月' / 'note.txt').read_bytes() == b'qsecond'
            # Drag the second note over the empty note, preserving its identity.
            xt.XTestFakeMotionEvent(display, -1, 740, 141, 0)
            flush()
            xt.XTestFakeButtonEvent(display, 1, 1, 0)
            flush()
            for x in (710, 675, 630, 600, 565):
                xt.XTestFakeMotionEvent(display, -1, x, 141, 0)
                flush()
            xt.XTestFakeButtonEvent(display, 1, 0, 0)
            flush()
            time.sleep(2.4)
            header, pinned, second_note, blank = records()
            assert header['active'] == 1 and second_note[1]['document']['body'] == 'Saved'
            key('w', True)
            shift = x11.XKeysymToKeycode(display, 0xffe1)
            xt.XTestFakeKeyEvent(display, shift, 1, 0)
            key('t', True)
            xt.XTestFakeKeyEvent(display, shift, 0, 0)
            flush()
            slide(259, 340, 286)  # drag the folder divider to 256px
            special(ord("b"), (0xffe3,0xffe1))  # hide toolbar
            request_close()
            assert app.wait(timeout=4) == 0
            header, pinned, blank, reopened = records()
            workspace = pinned[1]['workspace']
            assert header['clean_exit'] and header['active'] == 2, header
            assert pinned[1]['view']['pinned'] and not reopened[1]['view']['pinned']
            assert workspace['sidebar'] and workspace['width'] == 256 and workspace['hide_toolbar'], workspace
            assert len(workspace['tree']['roots']) == 2 and workspace['tree']['roots'][1][1], workspace
            assert len(workspace['tree']['expanded']) == 4, workspace
        with start() as app:
            key('x')
            key('s', True)
            assert (second / '12月' / 'note.txt').read_bytes() == b'xqsecond'
            click(106, 231)  # restored favorite's child after hiding the toolbar
            key('b', True)
            key('b', True)
            request_close()
            assert app.wait(timeout=4) == 0
            header, pinned, blank, reopened = records()
            assert header['active'] == 2 and pinned[1]['view']['pinned']
            assert pinned[1]['workspace'] == workspace
        print('Folder tree, filter, pins, reopen and restoration OK', flush=True)


def drag(x, y, end_x, end_y, modifier=0xffe9):
    # Alt for a rectangle, Ctrl for adding a selection.
    code = x11.XKeysymToKeycode(display, modifier)
    xt.XTestFakeMotionEvent(display, -1, x, y, 0)
    xt.XTestFakeKeyEvent(display, code, 1, 0)
    xt.XTestFakeButtonEvent(display, 1, 1, 0)
    flush()
    xt.XTestFakeMotionEvent(display, -1, end_x, end_y, 0)
    flush()
    xt.XTestFakeButtonEvent(display, 1, 0, 0)
    xt.XTestFakeKeyEvent(display, code, 0, 0)
    flush()


def selection_check():
    ctrl, alt = 0xffe3, 0xffe9
    source = 'abcdef\nx\na\tb'
    with document('複数位置.txt', '\ufeff' + source) as check:
        def saved_and_reversible(expected):
            key('s', True)
            check('\ufeff' + expected)
            undo_save()
            check('\ufeff' + source)

        drag(163, 205, 170, 250)
        key('q')
        saved_and_reversible('abqdef\nx q\na q b')
        for symbol in [0xffff, 0xff08]:  # Delete and Backspace skip empty rows
            drag(170, 250, 156, 205)
            special(symbol)
            saved_and_reversible('adef\nx\na b')
        click(149, 202)
        for y in (225, 249, 249):
            drag(149, y, 149, y, ctrl)
        key('y')
        saved_and_reversible('yabcdef\nyx\nya\tb')
        key('a', True)
        key('c', True)
        click(149, 202)
        special(0xff54, (ctrl, alt))
        key('v', True)
        click(595, 441)  # cancel mismatched paste
        key('s', True)
        check('\ufeff' + source)
        key('v', True)
        click(728, 440)
        saved_and_reversible(source + 'abcdef\n' + source + 'x\na\tb')
        drag(149, 202, 149, 249)
        key('v', True)
        saved_and_reversible('abcdefabcdef\nxx\na\tba\tb')
        drag(149, 202, 149, 249)
        special(0xff1b)  # Escape leaves only the primary caret.
        key('j')
        saved_and_reversible('abcdef\nx\nja\tb')

    with document('狭い矩形.txt', '\ufeffabc\nx\nabc') as check:
        drag(157, 203, 159, 249)
        special(0xffff)
        key('s', True)
        check('\ufeffac\nx\nac')
        undo_save()
        check('\ufeffabc\nx\nabc')

    with document('タブの結合.txt', '\ufeff\tAB\nCD') as check:
        drag(156, 203, 191, 203)
        drag(177, 203, 163, 226, ctrl)
        key('z')
        key('s', True)
        check('\ufeff z')
        undo_save()
        check('\ufeff\tAB\nCD')


def display_check():
    with TemporaryDirectory() as directory:
        root = Path(directory)
        env = dict(os.environ, NISABA_STATE_DIR=directory, NISABA_RECOVERY='0',
                   XDG_RUNTIME_DIR=directory)
        path = root / 'sample.txt'
        path.write_bytes(b'no session')
        settings = root / 'display.json'
        for first in [True, False]:
            app = subprocess.Popen([sys.argv[1], path], env=env)
            try:
                time.sleep(1.7)
                key(',', True)
                if first:
                    click(366, 315)
                    click(456, 313)
                    click(580, 392)
                    click(726, 392)
                    click(620, 314)
                    assert json.loads(settings.read_bytes()) == dict(
                        version=1, margin='bytes', ruler='byte', guide=40,
                        visible=True, marks=['tab', 'lf'])
                else:
                    click(370, 315)
                    restored = json.loads(settings.read_bytes())
                    assert restored['margin'] == 'number' and restored['guide'] == 40
                    assert restored['marks'] == ['tab', 'lf']
                    click(385, 510)
                    reset = json.loads(settings.read_bytes())
                    assert reset['margin'] == 'chars' and not reset['visible']
                    assert reset['guide'] == 0 and reset['ruler'] == 'column'
                assert app.poll() is None and path.read_bytes() == b'no session'
                assert not (root / 'recovery/session.v1').exists()
            finally:
                app.kill()
                app.wait(timeout=5)
        print('Independent display settings and reset OK', flush=True)


selection_check()
display_check()


def search_check():
    ctrl, shift = 0xffe3, 0xffe1
    source = '\ufeffalpha\r\nbeta\r\n日本語'
    with document('置換.txt', source) as check:
        key('h', True)
        key('a')
        special(0xff09)  # Tab into replacement
        key('x')
        special(0xff0d)
        click(1035, 221)
        key('s', True)
        check('\ufeffxlpha\r\nbeta\r\n日本語')
        undo_save()
        check(source)
        click(1090, 221)
        click(1090, 221)
        key('s', True)
        check(source.replace('a', 'x'))
        undo_save()
        check(source)
        special(0xff1b)
        key('f', True)
        key('b')
        special(0xff0d)
        special(0xff1b)
        key('w')
        key('s', True)
        check(source.replace('b', 'w'))

    variants = '\ufeffガ/ｶﾞ/が/カ\u3099/か\u3099/Ｚ'
    with document('表記ゆれ.txt', variants) as check:
        special(0xff53, [shift])
        key('h', True)  # use selected ガ as the query
        special(0xff09)
        key('x')
        for x in [570, 620, 663]:
            click(x, 256)
        time.sleep(.3)
        click(1090, 221)
        click(1090, 221)
        key('s', True)
        check('\ufeffx/x/x/x/x/Ｚ')
        undo_save()
        check(variants)
        special(0xff1b)
        key('f', True)
        key('z')
        click(1045, 186)  # history
        click(500, 700)  # restore query, replacement and comparison options
        time.sleep(.3)
        click(1090, 221)
        click(1090, 221)
        key('s', True)
        check('\ufeffx/x/x/x/x/Ｚ')

    with document('指定列.csv', '\ufeffa,a\nb,a') as check:
        key('h', True)
        key('a')
        special(0xff09)
        key('x')
        click(168, 256)  # one-based column number
        key('2')
        time.sleep(.3)
        click(1090, 221)
        click(1090, 221)
        key('s', True)
        check('\ufeffa,x\nb,x')
        undo_save()
        check('\ufeffa,a\nb,a')

    with document('再引用.csv', 'aa,a') as check:
        key('h', True)
        key('a')
        special(0xff09)
        key(',')
        click(168, 256)
        special(0xff0d)
        click(1035, 221)
        time.sleep(.3)
        click(1035, 221)  # continue inside the newly quoted field
        click(1035, 221)
        key('s', True)
        check('",,",a')
        undo_save()
        check('",a",a')

    with document('ゼロ幅.txt', 'ab') as check:
        key('h', True)
        special(ord('4'), [shift])  # end-of-line
        special(0xff09)
        key('x')
        click(455, 256)  # regex
        special(0xff0d)
        for _ in range(3):
            click(1035, 221)
        key('s', True)
        check('abx')
        undo_save()
        check('ab')

    with document('選択内.txt', 'aaaa') as check:
        key('q')
        special(0xff53, [shift])  # Shift+Right x 2
        special(0xff53, [shift])
        key('h', True)
        key('a')
        key('z', True)  # must not undo the q in the document
        special(0xff09)
        key('x')
        click(109, 256)
        time.sleep(.3)
        click(1090, 221)
        click(1090, 221)
        key('s', True)
        check('qxxaa')
        undo_save()
        check('qaaaa')

    with TemporaryDirectory() as folder:
        root = Path(folder)
        first, second = root / 'first.txt', root / 'second.txt'
        first.write_bytes(b'first')
        second.write_bytes(b'line1\r\nzeta')
        env = dict(os.environ, NISABA_STATE_DIR=str(root / 'state'), XDG_RUNTIME_DIR=folder)
        app = subprocess.Popen([sys.argv[1], first], env=env)
        try:
            time.sleep(2)
            key('q')
            special(ord('f'), [ctrl, shift])
            key('z')
            special(0xff0d)
            time.sleep(.4)
            second.write_bytes(b'external\r\nzeta')
            click(235, 700)  # stale Grep result must not open
            special(0xff1b)
            key('j')
            special(ord('f'), [ctrl, shift])
            key('z')
            special(0xff0d)
            time.sleep(.4)
            click(235, 700)
            special(0xff1b)
            key('v')
            key('s', True)
            assert second.read_bytes() == b'external\r\nveta', second.read_bytes()
            assert first.read_bytes() == b'first'
            special(ord('f'), [ctrl, shift])
            key('f')
            special(0xff0d)
            time.sleep(.4)
            click(235, 700)  # first.txt has unsaved text before the disk hit
            special(0xff1b)
            key('d')
            key('s', True)
            assert second.read_bytes() == b'external\r\nvdeta', second.read_bytes()
            key('f', True)
            key('q')
            click(225, 220)  # all tabs, including unsaved first.txt
            time.sleep(.4)
            click(235, 700)
            special(0xff1b)
            key('k')
            key('s', True)
            assert first.read_bytes() == b'kjfirst', first.read_bytes()
            assert app.poll() is None
            print('Grep, external change, unsaved tab OK')
        finally:
            app.terminate()
            app.wait(timeout=5)


search_check()


def macro_check():
    record, play, enter, escape = 0xffc3, 0xffc4, 0xff0d, 0xff1b

    def save_recording():
        special(record)
        for c in 'test':
            key(c)
        special(enter)

    def count(n):
        click(445, 185)
        key('a', True)
        for ch in str(n):
            key(ch)
        special(enter)

    with document('相対移動.txt', 'abcdef') as check:
        special(record)
        key('x')
        special(0xff53)
        special(record)
        for c in 'test':
            key(c)
        click(455, 187)  # assign Ctrl+1 and save
        click(162, 218)
        click(392, 185)
        key('1', True)
        key('s', True)
        check('xaxbcdef')
        undo_save()
        check('xabcdef')
        count(3)
        key('s', True)
        check('xaxbxcxdef')
        undo_save()
        check('xabcdef')
        click(602, 187)  # to end
        key('s', True)
        check('xaxbxcxdxexf')
        undo_save()
        check('xabcdef')

    with document('移動の桁.txt', 'abc\nx\nabc') as check:
        special(record)
        special(0xff57)  # End
        special(0xff54)  # Down through a shorter line
        key('c', True)   # no selection or edit, keep the remembered column
        special(0xff54)
        key('t')
        save_recording()
        key('s', True)
        check('abc\nx\nabct')
        undo_save()
        check('abc\nx\nabc')
        special(0xff50, [0xffe3])
        special(play)
        key('s', True)
        check('abc\nx\nabct')

    with document('検索操作.txt', 'ab-ab-ab') as check:
        special(record)
        key('f', True)
        key('b')
        special(enter)
        time.sleep(.25)
        special(escape)
        key('c')
        save_recording()
        count(3)  # last search misses. Do not wrap or insert another c.
        key('s', True)
        check('ac-ac-ac')
        undo_save()
        check('ac-ab-ab')

    with document('置換操作.txt', 'ab-ab-ab') as check:
        special(record)
        key('h', True)
        key('b')
        special(0xff09)
        key('x')
        special(enter)
        time.sleep(.25)
        click(1030, 265)
        special(escape)
        save_recording()
        special(play)
        key('s', True)
        check('ax-ax-ab')
        undo_save()
        check('ax-ab-ab')

    with document('列操作.tsv', '\ufeffa\t1\nb\t2\nc\t3') as check:
        special(record)
        click(855, 290)  # relative row +1, column 2
        key('x')
        click(153, 55)
        save_recording()
        special(play)
        key('s', True)
        check('\ufeffa\t1\nb\tx\nc\tx')
        undo_save()
        check('\ufeffa\t1\nb\tx\nc\t3')

    with document('進捗なし.txt', 'ab') as check:
        special(record)
        key('x')
        save_recording()
        click(610, 186)
        key('s', True)
        check('xxab')
        undo_save()
        check('xab')

    with TemporaryDirectory() as folder:
        root = Path(folder)
        path = root / 'reload.txt'
        path.write_text('abc')
        env = dict(os.environ, NISABA_STATE_DIR=folder, XDG_RUNTIME_DIR=folder)
        for launch in range(2):
            app = subprocess.Popen([sys.argv[1], path], env=env)
            try:
                time.sleep(2)
                if not launch:
                    special(record)
                    key('x')
                    special(record)
                    for c in 'test':
                        key(c)
                    click(455, 187)
                    click(162, 218)
                    click(392, 185)
                    entries = json.loads((root / 'macros.json').read_bytes())['entries']
                    assert entries[0]['key'] == 1
                    assert entries[0]['steps'] == [{'Text': 'x'}]
                    undo_save()
                    assert path.read_bytes() == b'abc'
                    request_close()
                    assert app.wait(timeout=5) == 0
                    continue
                key('1', True)
                key('s', True)
                assert path.read_bytes() == b'xabc'
                if os.environ.get('NISABA_TEST_CONTINUOUS'):
                    for change_tab in [False, True]:
                        count(100000)
                        if change_tab:
                            special(0xff09, [0xffe3])
                            time.sleep(.8)
                            # Other tab should still be a blank draft.
                            special(0xff09, [0xffe3])
                        else:
                            special(escape)
                        time.sleep(.8)
                        key('s', True)
                        data = path.read_bytes()
                        assert data.endswith(b'abc') and 4 < len(data) < 100004, len(data)
                        undo_save()
                        assert path.read_bytes() == b'xabc'
                        print('Stopped by tab switch' if change_tab else 'Stopped by Escape', len(data)-4)
                click(664, 188)
                click(664, 188)
                assert not json.loads((root / 'macros.json').read_bytes())['entries']
                print('Macro persistence, binding and deletion OK')
            finally:
                if app.poll() is None:
                    app.terminate()
                    app.wait(timeout=5)


macro_check()


def keyboard_check():
    ctrl, shift, enter, esc = 0xffe3, 0xffe1, 0xff0d, 0xff1b

    def palette():
        special(ord('p'), [ctrl, shift])

    def type_word(word):
        for letter in word:
            key(letter)

    def command(word):
        palette()
        type_word(word)
        special(enter)

    def settings():
        palette()
        click(748, 200)

    with document('行移動とパレット.txt', '\ufeffabc\r\ndef') as check:
        key('g', True)
        key('2')
        special(enter)
        key('x')
        command('save')
        check('\ufeffabc\r\nxdef')
        command('undo')
        key('s', True)
        check('\ufeffabc\r\ndef')
        click(158, 205)
        special(0xff54, [ctrl, 0xffe9])
        special(0xff50, [ctrl])
        key('y')
        key('s', True)
        check('\ufeffyabc\r\ndef')
        undo_save()
        check('\ufeffabc\r\ndef')
        special(0xffc3)
        key('z')
        special(0xffc3)
        type_word('sample')
        special(enter)
        command('sample')
        key('s', True)
        check('\ufeffzzabc\r\ndef')
        undo_save()
        check('\ufeffzabc\r\ndef')
        special(0xffc3)
        key('y')
        special(0xffc3)
        type_word('second')
        special(enter)
        settings()
        click(788, 167)  # reload must retain the second macro
        special(esc)
        special(0xffc4)
        key('s', True)
        check('\ufeffzyyabc\r\ndef')

    with TemporaryDirectory() as directory:
        root = Path(directory)
        path = root / 'sample.txt'
        exported = root / 'export.json'
        saved = root / 'keymap.json'
        original = str(exported)
        path.write_text(original)
        env = dict(os.environ, NISABA_STATE_DIR=directory, XDG_RUNTIME_DIR=directory, NISABA_SEERE_DIR=directory)
        for launch in range(2):
            app = subprocess.Popen([sys.argv[1], path], env=env)
            try:
                time.sleep(2)
                if not launch:
                    key('a', True)
                    key('c', True)
                    special(0xff50, [ctrl])
                    command('keyboard')
                    type_word('undo')
                    special(enter)
                    key('a', True)
                    special(esc)
                    assert not saved.exists()
                    special(enter)
                    key('a', True)
                    special(enter)
                    changes = {v['id']: v['keys'] for v in json.loads(saved.read_bytes())['bindings']}
                    assert changes == {'edit.undo': ['Ctrl+A'], 'edit.selectAll': []}, changes
                    special(esc)
                    settings()
                    click(415, 610)
                    key('v', True)
                    special(enter)
                    assert json.loads(exported.read_bytes())['version'] == 1
                    special(esc)
                    request_close()
                    assert app.wait(timeout=5) == 0
                    continue
                key('q')
                key('z', True)
                key('s', True)
                assert path.read_text() == 'q' + original, path.read_text()
                key('a', True)
                key('s', True)
                assert path.read_text() == original
                settings()
                click(836, 611)
                special(enter)
                assert not json.loads(saved.read_bytes())['bindings']
                special(esc)
                key('a', True)
                key('c', True)
                settings()
                click(310, 611)
                key('v', True)
                special(enter)
                assert not json.loads(saved.read_bytes())['bindings']
                special(enter)
                assert len(json.loads(saved.read_bytes())['bindings']) == 2
                special(esc)
                settings()
                type_word('undo')
                click(700, 565)
                special(enter)
                changes = {v['id']: v['keys'] for v in json.loads(saved.read_bytes())['bindings']}
                assert changes == {'edit.undo': [], 'edit.selectAll': []}
                special(esc)
                settings()
                type_word('undo')
                click(781, 565)
                special(enter)
                assert json.loads(saved.read_bytes())['bindings'] == [{'id': 'edit.selectAll', 'keys': []}]
                special(esc)
                print('Shortcut reassignment, cancel, persistence, unbind, reset, export and preview OK')
            finally:
                if app.poll() is None:
                    app.terminate()
                    app.wait(timeout=5)


keyboard_check()


def preferences_check():
    enter, esc, down = 0xff0d, 0xff1b, 0xff54

    def open_settings():
        click(1105, 55)

    def choose(word, steps=None):
        key('a', True)
        for ch in word:
            key(ch)
        special(enter)
        if steps is not None:
            for _ in range(steps):
                special(down)
            special(enter)

    with TemporaryDirectory() as folder:
        root = Path(folder)
        export = root / 'shared.json'
        doc = root / 'note.txt'
        doc.write_text(str(export))
        for profile in ['one', 'two', 'two']:
            state = root / profile
            state.mkdir(exist_ok=True)
            env = dict(os.environ, NISABA_STATE_DIR=str(state), XDG_RUNTIME_DIR=folder,
                       NISABA_RECOVERY='0')
            local = state / 'display.json'
            shortcuts = state / 'keymap.json'
            if profile == 'one':
                shortcuts.write_text(json.dumps(dict(version=1,bindings=[dict(id='edit.undo',keys=['F9'])])))
            app = subprocess.Popen([sys.argv[1], doc], env=env)
            try:
                time.sleep(2)
                assert app.poll() is None
                key('a', True)
                key('c', True)
                special(0xff50, [0xffe3])
                if profile == 'one':
                    open_settings()
                    choose('tone', 2)
                    choose('width', 1)
                    choose('indent', 1)
                    choose('character')
                    choose('crlf')
                    o = json.loads(local.read_bytes())['options']
                    assert o['tone'] == 'dark' and o['tab_width'] == 8 and o['indent'] == 4, o
                    assert o['character'] is False and o['crlf'] is True
                    special(esc)
                    open_settings()
                    click(340, 645)
                    click(340, 380)  # include shortcuts
                    key('v', True)
                    special(enter)
                    data = json.loads(export.read_bytes())
                    assert 'keymap' in data and folder not in export.read_text()
                    assert not (state / 'recovery/session.v1').exists()
                elif not local.exists():
                    open_settings()
                    click(225, 645)
                    key('v', True)
                    special(enter)
                    assert not local.exists() and not shortcuts.exists()
                    special(esc)
                    assert not local.exists() and not shortcuts.exists()
                    click(225, 645)
                    key('v', True)
                    special(enter)
                    special(enter)
                    assert local.read_bytes() == (root / 'one/display.json').read_bytes()
                    assert json.loads(shortcuts.read_bytes())['bindings'] == [dict(id='edit.undo',keys=['F9'])]
                else:
                    key('q')
                    special(0xffc6)  # F9 undoes the insertion
                    key('s', True)
                    assert doc.read_text() == str(export)
                    key('u')
                    open_settings()
                    click(916, 645)
                    special(enter)
                    assert 'options' not in json.loads(local.read_bytes())
                    assert json.loads(shortcuts.read_bytes())['bindings'][0]['keys'] == ['F9']
                    special(esc)
                    key('s', True)
                    assert doc.read_text() == 'u' + str(export)
                    print('Settings search, combined migration, cancellation, restart, reset and unsaved edits OK')
            finally:
                app.terminate()
                app.wait(timeout=5)


preferences_check()


def operation_check():
    with TemporaryDirectory() as directory:
        root = Path(directory)
        folder = root / '原稿 A'
        folder.mkdir()
        state = root / 'state'
        env = dict(os.environ, NISABA_STATE_DIR=str(state), NISABA_RECOVERY='1',
                   XDG_RUNTIME_DIR=directory, XDG_DATA_HOME=str(root / 'data'))

        def name(value):
            key('a', True)
            for ch in value:
                key(ch)
            for down in (1, 0):
                xt.XTestFakeKeyEvent(display, x11.XKeysymToKeycode(display, 0xff0d), down, 0)
            flush()
            time.sleep(.4)

        app = subprocess.Popen([sys.argv[1], folder], env=env)
        try:
            time.sleep(1.5)
            click(196, 216)
            click(398, 384)
            name('a')
            assert (folder / 'a').read_bytes() == b''
            key('m')
            key('s', True)
            key('n')
            click(244, 245)
            click(383, 384)
            name('b')
            assert (folder / 'b').read_bytes() == b'm'
            click(244, 245)
            click(451, 384)
            name('b')  # Collision leaves both paths and the name field intact.
            assert (folder / 'a').read_bytes() == (folder / 'b').read_bytes() == b'm'
            name('c')
            assert not (folder / 'a').exists()
            assert (folder / 'c').read_bytes() == b'm'
            click(196, 216)
            click(527, 384)
            name('d')
            assert (folder / 'd').is_dir()
            click(196, 216)
            click(618, 384)
            name('e')
            assert not folder.exists()
            assert (root / 'e' / 'c').read_bytes() == b'm'
            assert app.poll() is None
        finally:
            app.kill()
            app.wait(timeout=5)

        app = subprocess.Popen([sys.argv[1]], env=env)
        try:
            time.sleep(1.5)
            key('s', True)
            assert (root / 'e' / 'c').read_bytes() == b'mn'
            assert (root / 'e' / 'b').read_bytes() == b'm'
            assert not folder.exists()
            print('Tree create, duplicate, collision, rename, crash recovery and save OK')
        finally:
            app.kill()
            app.wait(timeout=5)


operation_check()
workspace_check()


with TemporaryDirectory() as directory:
    path = Path(directory) / '文章.txt'
    path.write_bytes(b'1234\r\n')
    journal = Path(directory) / 'recovery' / 'session.v1'
    env = dict(os.environ, NISABA_STATE_DIR=directory,
               XDG_RUNTIME_DIR=directory, NISABA_RECOVERY='1')

    @contextmanager
    def launch(*args):
        app = subprocess.Popen([sys.argv[1], *args], env=env)
        try:
            time.sleep(1.7)
            assert app.poll() is None, app.returncode
            yield app
        finally:
            if app.poll() is None:
                app.kill()
            app.wait(timeout=4)

    def records():
        return [json.loads(row.split(b'\t', 1)[1]) for row in journal.read_bytes().splitlines()]

    with launch(path):
        key('q')
        key('n', True)
        key('a')
        time.sleep(2.5)
        header, *tabs = records()
        assert header['active'] == 2 and (not header['clean_exit']), header
        assert len(tabs) == 3
        assert path.read_bytes() == b'1234\r\n'
    with launch() as app:
        key('b')
        request_close()
        click(353, 55)  # Keep work and quit
        assert app.wait(timeout=4) == 0
        header, *tabs = records()
        assert header['clean_exit']
        assert tabs[2][1]['document']['body']['Captured']['text'] == 'ab', tabs
    with launch() as app:
        key('w', True)
        click(436, 55)  # Discard only this tab
        key('s', True)
        assert path.read_bytes() == b'q1234\r\n', records()
        assert len(records()) == 3
        assert records()[2][1]['document']['body'] == 'Saved'
        key('z')
        time.sleep(2.5)
    path.write_bytes(b'external')
    with launch() as app:
        key('x')
        time.sleep(2.5)
        tab = records()[2][1]
        assert tab['document']['origin'] is None and tab['view']['rescued'] == '文章.txt', tab
        assert tab['document']['body']['Captured']['text'] == 'qzx1234\r\n', tab
        request_close()
        click(505, 55)  # Discard all and quit
        assert app.wait(timeout=4) == 0
        assert not journal.exists()
        assert path.read_bytes() == b'external'
    print('Session OK', flush=True)

    # Lose just one record, then kill the process while it is recovering.
    with launch():
        key('l')
        key('n', True)
        key('m')
        time.sleep(2.5)
    lines = journal.read_bytes().splitlines(keepends=True)
    assert len(lines) == 3
    lines[1] = b'!' + lines[1][1:]
    journal.write_bytes(b''.join(lines))
    with launch():
        assert journal.exists()
        backup, = journal.parent.glob('damaged-*.v1')
        assert backup.read_bytes() == lines[1]
    with launch() as app:
        key('o')
        request_close()
        click(353, 55)  # Keep work and quit
        assert app.wait(timeout=4) == 0
        header, tab = records()
        assert header['clean_exit']
        assert tab[1]['document']['body']['Captured']['text'] == 'mo'
        assert len(list(journal.parent.glob('damaged-*.v1'))) == 1
    print('Repeated crash during recovery OK', flush=True)

    if os.environ.get('NISABA_TEST_CONTINUOUS'):
        with launch():
            for _ in range(33):
                key('t')
                time.sleep(0.8)
            header, tab = records()
            text = tab[1]['document']['body']['Captured']['text']
            assert not header['clean_exit'] and text.startswith('mott'), text
            print('Checkpoint during continuous input OK', flush=True)
PY
