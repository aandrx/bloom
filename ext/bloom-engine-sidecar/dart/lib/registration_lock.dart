// Per-registration ownership lock.
//
// The state directory is a registration: one process at a time may open it. The
// daemon removes its listener before cancelling the old sidecar, so a successor
// can otherwise start while the old sidecar is still draining. This lock is the
// sidecar's own authority over the registration, independent of how it was
// started or how long its parent lives.
//
// The lock is an exclusive, non-blocking `flock` on the directory itself. No
// separate lockfile is created or left behind.
// It is advisory: it coordinates Bloom sidecars (and the live probe) that use
// this helper, not noncooperating OpenBubbles or older binaries.
//
// Success intentionally keeps the native directory stream and its descriptor
// open until the OS process exits. Closing the daemon socket or stopping the
// parent must not release the claim while the sidecar is still alive.
import 'dart:convert';
import 'dart:ffi';
import 'dart:io';

const int _lockExclusive = 2; // LOCK_EX
const int _lockNonBlocking = 4; // LOCK_NB

// Keep every claimed directory stream reachable for the life of the process.
// These are deliberately never closed; see the lifecycle note above.
final Set<Pointer<Void>> _heldDirectoryStreams = <Pointer<Void>>{};

/// Claim [stateDirectory] for this process.
///
/// Returns the canonical directory path when the non-blocking exclusive lock was
/// acquired, or null on any failure. Failure is closed: an unsupported platform,
/// an invalid path, a symbol resolution failure or a held lock all return null.
///
/// The caller must use the returned canonical path for engine state, so symlink
/// aliases resolve to the same registration as the lock.
String? tryClaimRegistrationDirectory(String stateDirectory) {
  if (!Platform.isLinux && !Platform.isMacOS) return null;
  if (stateDirectory.isEmpty || stateDirectory.contains('\u0000')) return null;

  final String canonical;
  try {
    canonical = Directory(stateDirectory).resolveSymbolicLinksSync();
    if (FileSystemEntity.typeSync(canonical) !=
        FileSystemEntityType.directory) {
      return null;
    }
  } catch (_) {
    return null;
  }
  return _claim(canonical);
}

String? _claim(String canonicalPath) {
  final libc = _loadLibc();
  if (libc == null) return null;

  final pathBytes = utf8.encode(canonicalPath);
  final pathPointer = libc.malloc(pathBytes.length + 1);
  if (pathPointer == nullptr) return null;
  try {
    for (var index = 0; index < pathBytes.length; index++) {
      pathPointer[index] = pathBytes[index];
    }
    pathPointer[pathBytes.length] = 0;

    final directory = libc.opendir(pathPointer);
    if (directory == nullptr) return null;
    final descriptor = libc.dirfd(directory);
    if (descriptor < 0) {
      libc.closedir(directory);
      return null;
    }
    if (libc.flock(descriptor, _lockExclusive | _lockNonBlocking) != 0) {
      libc.closedir(directory);
      return null;
    }
    // Deliberately retain the stream and descriptor until process exit.
    _heldDirectoryStreams.add(directory);
    return canonicalPath;
  } finally {
    libc.free(pathPointer);
  }
}

class _Libc {
  _Libc() {
    final process = DynamicLibrary.process();
    opendir = process.lookupFunction<_OpenDirNative, _OpenDirDart>('opendir');
    dirfd = process.lookupFunction<_DirFdNative, _DirFdDart>('dirfd');
    flock = process.lookupFunction<_FlockNative, _FlockDart>('flock');
    closedir =
        process.lookupFunction<_CloseDirNative, _CloseDirDart>('closedir');
    malloc = process.lookupFunction<_MallocNative, _MallocDart>('malloc');
    free = process.lookupFunction<_FreeNative, _FreeDart>('free');
  }

  late final _OpenDirDart opendir;
  late final _DirFdDart dirfd;
  late final _FlockDart flock;
  late final _CloseDirDart closedir;
  late final _MallocDart malloc;
  late final _FreeDart free;
}

_Libc? _libc;

_Libc? _loadLibc() {
  final loaded = _libc;
  if (loaded != null) return loaded;
  try {
    return _libc = _Libc();
  } catch (_) {
    return null;
  }
}

typedef _OpenDirNative = Pointer<Void> Function(Pointer<Uint8>);
typedef _OpenDirDart = Pointer<Void> Function(Pointer<Uint8>);
typedef _DirFdNative = Int32 Function(Pointer<Void>);
typedef _DirFdDart = int Function(Pointer<Void>);
typedef _FlockNative = Int32 Function(Int32, Int32);
typedef _FlockDart = int Function(int, int);
typedef _CloseDirNative = Int32 Function(Pointer<Void>);
typedef _CloseDirDart = int Function(Pointer<Void>);
typedef _MallocNative = Pointer<Uint8> Function(Size);
typedef _MallocDart = Pointer<Uint8> Function(int);
typedef _FreeNative = Void Function(Pointer<Uint8>);
typedef _FreeDart = void Function(Pointer<Uint8>);
