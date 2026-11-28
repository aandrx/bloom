// Per-registration lock regressions.
//
// These are process-based: an owner is a real Dart process using the production
// helper, and contenders are separate processes. The worker itself never imports
// the engine, so the suite needs no library, keychain, account or network.
import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:test/test.dart';

const Duration _waitTimeout = Duration(seconds: 15);
const String _fixture = 'test/fixtures/registration_owner.dart';
final bool _posix = Platform.isLinux || Platform.isMacOS;

class _LineReader {
  _LineReader(Stream<List<int>> stream) {
    _subscription =
        stream.transform(utf8.decoder).transform(const LineSplitter()).listen(
      (line) {
        if (_waiters.isNotEmpty) {
          _waiters.removeAt(0).complete(line);
        } else {
          _lines.add(line);
        }
      },
      onError: (Object error, StackTrace stack) {
        while (_waiters.isNotEmpty) {
          _waiters.removeAt(0).completeError(error, stack);
        }
      },
      onDone: () {
        while (_waiters.isNotEmpty) {
          _waiters.removeAt(0).completeError(
                StateError('stream closed before a line was read'),
              );
        }
      },
    );
  }

  final List<String> _lines = <String>[];
  final List<Completer<String>> _waiters = <Completer<String>>[];
  late final StreamSubscription<String> _subscription;

  Future<String> next() {
    if (_lines.isNotEmpty) return Future<String>.value(_lines.removeAt(0));
    final waiter = Completer<String>();
    _waiters.add(waiter);
    return waiter.future.timeout(
      _waitTimeout,
      onTimeout: () {
        _waiters.remove(waiter);
        throw TimeoutException('owner produced no line');
      },
    );
  }

  Future<void> dispose() => _subscription.cancel();
}

class _Owner {
  _Owner({
    required this.process,
    required this.lines,
    required this.errors,
    required this.canonical,
  });

  final Process process;
  final _LineReader lines;
  final _LineReader errors;
  final String canonical;

  Future<void> send(String command) async {
    process.stdin.writeln(command);
    await process.stdin.flush();
  }

  Future<void> exitCleanly() async {
    await send('exit');
    final code = await process.exitCode.timeout(_waitTimeout);
    expect(code, 0, reason: 'owner should exit cleanly');
  }

  Future<void> killOwner() async {
    process.kill(ProcessSignal.sigkill);
    await process.exitCode.timeout(_waitTimeout);
  }

  Future<void> dispose() async {
    try {
      process.kill(ProcessSignal.sigkill);
    } catch (_) {
      // Already gone.
    }
    try {
      await process.exitCode.timeout(const Duration(seconds: 5));
    } catch (_) {
      // Best-effort cleanup for a known spawned test process.
    }
    await lines.dispose();
    await errors.dispose();
  }
}

Future<_Owner> _startOwner(String state, String endpoint) async {
  final process = await Process.start(
    Platform.resolvedExecutable,
    <String>[_fixture, state, endpoint],
  );
  final lines = _LineReader(process.stdout);
  final errors = _LineReader(process.stderr);
  try {
    final ready = await lines.next();
    if (ready != 'ready') {
      throw StateError('owner did not become ready: $ready');
    }
    final canonicalLine = await lines.next();
    return _Owner(
      process: process,
      lines: lines,
      errors: errors,
      canonical: canonicalLine.replaceFirst('canonical ', ''),
    );
  } catch (_) {
    process.kill(ProcessSignal.sigkill);
    await process.exitCode.timeout(const Duration(seconds: 5));
    await lines.dispose();
    await errors.dispose();
    rethrow;
  }
}

Future<ProcessResult> _probe(String state, String endpoint) async {
  final process = await Process.start(
    Platform.resolvedExecutable,
    <String>[_fixture, state, endpoint, '--probe'],
  );
  final out = process.stdout.transform(utf8.decoder).join();
  final err = process.stderr.transform(utf8.decoder).join();
  try {
    final code = await process.exitCode.timeout(_waitTimeout);
    return ProcessResult(process.pid, code, await out, await err);
  } on TimeoutException {
    process.kill(ProcessSignal.sigkill);
    await process.exitCode;
    rethrow;
  }
}

void main() {
  late Directory root;

  setUp(() {
    root = Directory.systemTemp.createTempSync('bloom-reg-');
    addTearDown(() {
      if (root.existsSync()) root.deleteSync(recursive: true);
    });
  });

  test(
    'refuses a second owner for the same directory while the first serves a '
    'different endpoint',
    () async {
      final state = Directory('${root.path}/state')..createSync();
      final firstEndpoint = '${root.path}/owner-a.sock';
      final first = await _startOwner(state.path, firstEndpoint);
      addTearDown(first.dispose);

      expect(File(firstEndpoint).existsSync(), isTrue);
      final contenderEndpoint = '${root.path}/owner-b.sock';
      final result = await _probe(state.path, contenderEndpoint);
      expect(result.exitCode, 2, reason: 'stderr: ${result.stderr}');
      expect('${result.stdout}', isNot(contains('claimed')));
      expect('${result.stderr}', contains('registration-unavailable'));
      expect(File(contenderEndpoint).existsSync(), isFalse);

      // The owner still serves its own synthetic endpoint.
      final socket = await Socket.connect(
        InternetAddress(firstEndpoint, type: InternetAddressType.unix),
        0,
      );
      socket.destroy();
      await first.exitCleanly();
    },
    skip: !_posix,
  );

  test(
    'refuses a successor after the owner drops its endpoint but remains alive '
    'for drain',
    () async {
      final state = Directory('${root.path}/state')..createSync();
      final firstEndpoint = '${root.path}/owner-a.sock';
      final first = await _startOwner(state.path, firstEndpoint);
      addTearDown(first.dispose);

      await first.send('drop');
      expect(await first.lines.next(), 'endpoint-dropped');
      expect(File(firstEndpoint).existsSync(), isFalse);

      final result = await _probe(state.path, firstEndpoint);
      expect(result.exitCode, 2, reason: 'stderr: ${result.stderr}');
      expect('${result.stdout}', isNot(contains('claimed')));
      expect(File(firstEndpoint).existsSync(), isFalse);

      await first.exitCleanly();
      final successor = await _probe(state.path, firstEndpoint);
      expect(successor.exitCode, 0, reason: 'stderr: ${successor.stderr}');
      expect('${successor.stdout}', contains('claimed'));
    },
    skip: !_posix,
  );

  test(
    'treats a symlink alias as the same registration and returns the canonical '
    'directory',
    () async {
      final state = Directory('${root.path}/state')..createSync();
      final alias = Link('${root.path}/alias')..createSync(state.path);
      final canonical = state.resolveSymbolicLinksSync();
      final firstEndpoint = '${root.path}/owner-a.sock';
      final first = await _startOwner(alias.path, firstEndpoint);
      addTearDown(first.dispose);

      expect(first.canonical, canonical);

      final viaState = await _probe(state.path, '${root.path}/owner-b.sock');
      expect(viaState.exitCode, 2, reason: 'stderr: ${viaState.stderr}');
      final viaAlias = await _probe(alias.path, '${root.path}/owner-c.sock');
      expect(viaAlias.exitCode, 2, reason: 'stderr: ${viaAlias.stderr}');

      await first.exitCleanly();
    },
    skip: !_posix,
  );

  test(
    'allows owners of distinct registrations to run at the same time',
    () async {
      final stateA = Directory('${root.path}/state-a')..createSync();
      final stateB = Directory('${root.path}/state-b')..createSync();
      final first = await _startOwner(stateA.path, '${root.path}/owner-a.sock');
      addTearDown(first.dispose);
      final second =
          await _startOwner(stateB.path, '${root.path}/owner-b.sock');
      addTearDown(second.dispose);

      expect(first.canonical, stateA.resolveSymbolicLinksSync());
      expect(second.canonical, stateB.resolveSymbolicLinksSync());

      await first.exitCleanly();
      await second.exitCleanly();
    },
    skip: !_posix,
  );

  test(
    'allows reacquiring the registration after a clean owner exit',
    () async {
      final state = Directory('${root.path}/state')..createSync();
      final first = await _startOwner(state.path, '${root.path}/owner-a.sock');
      addTearDown(first.dispose);
      await first.exitCleanly();

      final second = await _startOwner(state.path, '${root.path}/owner-b.sock');
      addTearDown(second.dispose);
      expect(second.canonical, state.resolveSymbolicLinksSync());
      await second.exitCleanly();
    },
    skip: !_posix,
  );

  test(
    'allows reacquiring the registration after the owner is forcefully killed',
    () async {
      final state = Directory('${root.path}/state')..createSync();
      final first = await _startOwner(state.path, '${root.path}/owner-a.sock');
      addTearDown(first.dispose);
      await first.killOwner();

      final second = await _startOwner(state.path, '${root.path}/owner-b.sock');
      addTearDown(second.dispose);
      expect(second.canonical, state.resolveSymbolicLinksSync());
      await second.exitCleanly();
    },
    skip: !_posix,
  );

  test(
    'fails closed for an empty, missing, or non-directory path',
    () async {
      final empty = await _probe('', '${root.path}/owner.sock');
      expect(empty.exitCode, 2);
      expect('${empty.stdout}', isNot(contains('claimed')));

      final missing = '${root.path}/missing';
      final missingResult = await _probe(missing, '${root.path}/owner-a.sock');
      expect(missingResult.exitCode, 2);
      expect('${missingResult.stdout}', isNot(contains('claimed')));
      expect(Directory(missing).existsSync(), isFalse);

      final file = File('${root.path}/not-a-directory')
        ..writeAsStringSync('synthetic');
      final fileResult = await _probe(file.path, '${root.path}/owner-b.sock');
      expect(fileResult.exitCode, 2);
      expect('${fileResult.stdout}', isNot(contains('claimed')));
    },
    skip: !_posix,
  );
}
