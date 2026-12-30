/* Starts aiseed press with the Python inside aiseed press.app.
 *
 * Built twice by packaging/make-officepress-macos.sh:
 *   Contents/MacOS/aiseed press         (-DAPP) the program that Finder starts: the app
 *   Contents/Resources/bin/officepress  the command that brew links into its bin folder
 *
 * It is a program and not a shell script: for a script macOS cannot tell the processor, and it
 * may ask for Rosetta on Apple silicon. */
#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#ifdef __APPLE__
#include <mach-o/dyld.h>
#endif

int main(int argc, char **argv) {
    char raw[PATH_MAX], self[PATH_MAX], python[PATH_MAX + 64];
#ifdef __APPLE__
    uint32_t size = sizeof raw;
    if (_NSGetExecutablePath(raw, &size) != 0) return 127;
#else
    snprintf(raw, sizeof raw, "/proc/self/exe"); /* only to try the launcher on Linux */
#endif
    /* brew starts the command through a link: use the real place */
    if (!realpath(raw, self)) { perror("officepress"); return 127; }
    for (int i = 0; i < 2; i++) { /* the file name, then MacOS or bin */
        char *slash = strrchr(self, '/');
        if (!slash) return 127;
        *slash = 0;
    }
#ifdef APP
    snprintf(python, sizeof python, "%s/Resources/python/bin/python3", self);
#else
    snprintf(python, sizeof python, "%s/python/bin/python3", self);
#endif
    /* Finder gives no locale; the names of the files are in UTF-8 */
    if (!getenv("LC_ALL") && !getenv("LC_CTYPE") && !getenv("LANG")) setenv("LC_CTYPE", "UTF-8", 1);

    char **args = calloc((size_t)argc + 8, sizeof *args);
    if (!args) return 127;
    int n = 0;
    args[n++] = python;
    args[n++] = "-I"; /* not the settings and the packages of the user's own Python */
    args[n++] = "-B"; /* writes nothing into the app: that would break its signature */
    args[n++] = "-m";
    args[n++] = "officepress";
#ifdef APP
    args[n++] = "app";
    (void)argv;
#else
    for (int i = 1; i < argc; i++) args[n++] = argv[i];
#endif
    execv(python, args);
    perror(python);
    return 127;
}
