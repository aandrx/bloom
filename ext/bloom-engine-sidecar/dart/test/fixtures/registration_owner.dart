// Synthetic registration owner used by registration_lock_test.dart.
//
// It claims a state directory through the production helper, then either exits
// after binding a synthetic Unix endpoint (--probe) or holds the endpoint until
// told to drop it or exit. It never imports the engine.
import 'dart:convert';
import 'dart:io';

import '../../lib/registration_lock.dart';

Future<void> main(List<String> arguments) async {
  if (arguments.length < 2 || arguments.length > 3) {
    stderr
        .writeln('usage: registration_owner.dart <state> <endpoint> [--probe]');
    exitCode = 2;
    return;
  }
  final state = arguments[0];
  final endpoint = arguments[1];
  final probe = arguments.length == 3 && arguments[2] == '--probe';

  final canonical = tryClaimRegistrationDirectory(state);
  if (canonical == null) {
    stderr.writeln('registration-unavailable');
    exitCode = 2;
    return;
  }
  ServerSocket? server;
  try {
    server = await ServerSocket.bind(
      InternetAddress(endpoint, type: InternetAddressType.unix),
      0,
    );
  } catch (_) {
    stderr.writeln('endpoint-unavailable');
    exitCode = 3;
    return;
  }
  if (probe) {
    await server.close();
    if (File(endpoint).existsSync()) File(endpoint).deleteSync();
    stdout.writeln('claimed');
    await stdout.flush();
    return;
  }

  stdout.writeln('ready');
  stdout.writeln('canonical $canonical');
  await stdout.flush();

  await for (final command
      in stdin.transform(utf8.decoder).transform(const LineSplitter())) {
    if (command == 'drop') {
      await server?.close();
      server = null;
      if (File(endpoint).existsSync()) File(endpoint).deleteSync();
      stdout.writeln('endpoint-dropped');
      await stdout.flush();
    } else if (command == 'exit') {
      break;
    }
  }
  await server?.close();
  if (File(endpoint).existsSync()) File(endpoint).deleteSync();
}
