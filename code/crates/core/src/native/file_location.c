#include <fcntl.h>
#include <stdio.h>
#include <sys/param.h>
#include <string.h>
size_t docone_handle_path(int fd, char *buffer, size_t length) {
    char path[MAXPATHLEN];
    if (fcntl(fd, F_GETPATH, path) == -1) return 0;
    size_t n = strlen(path);
    if (n > length) return 0;
    memcpy(buffer, path, n);
    return n;
}

int docone_rename_exclusive(const char *from, const char *to) {
    return renamex_np(from, to, RENAME_EXCL);
}
