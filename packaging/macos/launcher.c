/* AegisLAN.app launcher (v2.5.1): a thin Mach-O shim that is the
 * bundle's CFBundleExecutable. It locates the real "aegislan" binary
 * sitting next to it in Contents/MacOS and execs it with --gui.
 *
 * Why not make the binary itself default to GUI when double-clicked?
 * Because the CLI contract is frozen: no-args in a terminal must run
 * the headless server exactly as it always has, and a no-TTY rule
 * would also misfire for systemd/docker-style launches. The bundle
 * carries the GUI implication instead — the binary never guesses.
 */
#include <limits.h>
#include <mach-o/dyld.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

int main(void) {
    char path[PATH_MAX];
    uint32_t size = sizeof(path);
    if (_NSGetExecutablePath(path, &size) != 0) {
        return 1;
    }
    char *slash = strrchr(path, '/');
    if (slash == NULL) {
        return 1;
    }
    *slash = '\0';
    char target[PATH_MAX];
    if (snprintf(target, sizeof(target), "%s/aegislan", path) >= (int)sizeof(target)) {
        return 1;
    }
    char *const argv[] = {target, "--gui", NULL};
    execv(target, argv);
    perror("aegislan launcher");
    return 1;
}
