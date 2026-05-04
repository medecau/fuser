/*
 * verify/fskit-lowlevel.c
 *
 * One-day verification spike for Phase 1 of the FSKit plan.
 * Proves that macFUSE 5.1+ bridges fuse_lowlevel_ops (inode-based) callbacks
 * through the FSKit backend, not just fuse_operations (path-based) callbacks.
 *
 * Decision gate:
 *   PASS  -> all eight callbacks fire -> continue to Phase 2 as designed.
 *   FAIL  -> callbacks don't fire     -> stop, escalate to maintainer.
 *
 * Build:
 *   cc -o /tmp/fskit-spike verify/fskit-lowlevel.c \
 *       $(pkg-config --cflags --libs fuse3) -lSystem
 *
 * Run (as root or with appropriate entitlements):
 *   /tmp/fskit-spike /Volumes/fskit-spike -o backend=fskit -f
 *
 * In a second shell:
 *   ls /Volumes/fskit-spike
 *   cat /Volumes/fskit-spike/hello
 *   umount /Volumes/fskit-spike
 *
 * This file is NOT part of the crate build; it is throwaway once the spike result is known.
 * Delete it (or leave it in verify/) after recording the decision.
 */

#define FUSE_USE_VERSION 35
#include <fuse_lowlevel.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <errno.h>
#include <sys/stat.h>
#include <sys/statvfs.h>

/* Filesystem layout:
 *   / (ino 1) — root directory
 *   /hello (ino 2) — regular file containing "Hello, FSKit!\n"
 */

#define ROOT_INO  1ULL
#define HELLO_INO 2ULL

static const char hello_content[] = "Hello, FSKit!\n";

static void fill_stat(fuse_ino_t ino, struct stat *st)
{
    memset(st, 0, sizeof(*st));
    st->st_ino = ino;
    if (ino == ROOT_INO) {
        st->st_mode  = S_IFDIR | 0755;
        st->st_nlink = 2;
    } else {
        st->st_mode  = S_IFREG | 0444;
        st->st_nlink = 1;
        st->st_size  = (off_t)sizeof(hello_content) - 1;
    }
}

/* ---- callbacks ---- */

static void op_init(void *userdata, struct fuse_conn_info *conn)
{
    (void)userdata; (void)conn;
    fprintf(stderr, "[spike] init fired\n");
}

static void op_destroy(void *userdata)
{
    (void)userdata;
    fprintf(stderr, "[spike] destroy fired\n");
}

static void op_lookup(fuse_req_t req, fuse_ino_t parent, const char *name)
{
    fprintf(stderr, "[spike] lookup parent=%llu name=%s\n",
            (unsigned long long)parent, name);
    if (parent == ROOT_INO && strcmp(name, "hello") == 0) {
        struct fuse_entry_param e;
        memset(&e, 0, sizeof(e));
        e.ino             = HELLO_INO;
        e.generation      = 1;
        e.attr_timeout    = 1.0;
        e.entry_timeout   = 1.0;
        fill_stat(HELLO_INO, &e.attr);
        fuse_reply_entry(req, &e);
    } else {
        fuse_reply_err(req, ENOENT);
    }
}

static void op_getattr(fuse_req_t req, fuse_ino_t ino,
                       struct fuse_file_info *fi)
{
    (void)fi;
    fprintf(stderr, "[spike] getattr ino=%llu\n", (unsigned long long)ino);
    if (ino != ROOT_INO && ino != HELLO_INO) {
        fuse_reply_err(req, ENOENT);
        return;
    }
    struct stat st;
    fill_stat(ino, &st);
    fuse_reply_attr(req, &st, 1.0);
}

static void op_opendir(fuse_req_t req, fuse_ino_t ino,
                       struct fuse_file_info *fi)
{
    fprintf(stderr, "[spike] opendir ino=%llu\n", (unsigned long long)ino);
    if (ino != ROOT_INO) {
        fuse_reply_err(req, ENOTDIR);
        return;
    }
    fuse_reply_open(req, fi);
}

static void op_readdir(fuse_req_t req, fuse_ino_t ino, size_t size,
                       off_t off, struct fuse_file_info *fi)
{
    (void)fi;
    fprintf(stderr, "[spike] readdir ino=%llu off=%lld\n",
            (unsigned long long)ino, (long long)off);
    if (ino != ROOT_INO) {
        fuse_reply_err(req, ENOTDIR);
        return;
    }
    char *buf = calloc(1, size);
    if (!buf) { fuse_reply_err(req, ENOMEM); return; }
    size_t used = 0;
    struct stat st;

    /* Entry: "." */
    if (off <= 0) {
        fill_stat(ROOT_INO, &st);
        size_t n = fuse_add_direntry(req, buf + used, size - used, ".", &st, 1);
        if (n <= size - used) used += n;
    }
    /* Entry: ".." */
    if (off <= 1) {
        fill_stat(ROOT_INO, &st);
        size_t n = fuse_add_direntry(req, buf + used, size - used, "..", &st, 2);
        if (n <= size - used) used += n;
    }
    /* Entry: "hello" */
    if (off <= 2) {
        fill_stat(HELLO_INO, &st);
        size_t n = fuse_add_direntry(req, buf + used, size - used, "hello", &st, 3);
        if (n <= size - used) used += n;
    }
    fuse_reply_buf(req, buf, used);
    free(buf);
}

static void op_releasedir(fuse_req_t req, fuse_ino_t ino,
                           struct fuse_file_info *fi)
{
    (void)ino; (void)fi;
    fprintf(stderr, "[spike] releasedir ino=%llu\n", (unsigned long long)ino);
    fuse_reply_err(req, 0);
}

static void op_open(fuse_req_t req, fuse_ino_t ino,
                    struct fuse_file_info *fi)
{
    fprintf(stderr, "[spike] open ino=%llu\n", (unsigned long long)ino);
    if (ino != HELLO_INO) { fuse_reply_err(req, EISDIR); return; }
    fuse_reply_open(req, fi);
}

static void op_read(fuse_req_t req, fuse_ino_t ino, size_t size,
                    off_t off, struct fuse_file_info *fi)
{
    (void)fi;
    fprintf(stderr, "[spike] read ino=%llu off=%lld size=%zu\n",
            (unsigned long long)ino, (long long)off, size);
    if (ino != HELLO_INO) { fuse_reply_err(req, ENOENT); return; }
    size_t len = sizeof(hello_content) - 1;
    if ((size_t)off >= len) { fuse_reply_buf(req, NULL, 0); return; }
    size_t n = len - (size_t)off;
    if (n > size) n = size;
    fuse_reply_buf(req, hello_content + off, n);
}

static void op_release(fuse_req_t req, fuse_ino_t ino,
                       struct fuse_file_info *fi)
{
    (void)ino; (void)fi;
    fuse_reply_err(req, 0);
}

static void op_forget(fuse_req_t req, fuse_ino_t ino, uint64_t nlookup)
{
    (void)ino; (void)nlookup;
    fuse_reply_none(req);
}

static void op_statfs(fuse_req_t req, fuse_ino_t ino)
{
    (void)ino;
    struct statvfs st;
    memset(&st, 0, sizeof(st));
    st.f_bsize   = 4096;
    st.f_frsize  = 4096;
    st.f_blocks  = 1000;
    st.f_bfree   = 900;
    st.f_bavail  = 900;
    st.f_files   = 100;
    st.f_ffree   = 98;
    st.f_namemax = 255;
    fuse_reply_statfs(req, &st);
}

int main(int argc, char *argv[])
{
    static const struct fuse_lowlevel_ops ops = {
        .init       = op_init,
        .destroy    = op_destroy,
        .lookup     = op_lookup,
        .forget     = op_forget,
        .getattr    = op_getattr,
        .opendir    = op_opendir,
        .readdir    = op_readdir,
        .releasedir = op_releasedir,
        .open       = op_open,
        .read       = op_read,
        .release    = op_release,
        .statfs     = op_statfs,
    };

    struct fuse_args args = FUSE_ARGS_INIT(argc, argv);
    struct fuse_session *se = fuse_session_new(&args, &ops, sizeof(ops), NULL);
    if (!se) { fprintf(stderr, "fuse_session_new failed\n"); return 1; }

    if (fuse_set_signal_handlers(se) != 0) {
        fprintf(stderr, "fuse_set_signal_handlers failed\n");
        fuse_session_destroy(se);
        return 1;
    }

    if (argc < 2) {
        fprintf(stderr, "usage: %s <mountpoint> [fuse-options]\n", argv[0]);
        fuse_session_destroy(se);
        return 1;
    }
    if (fuse_session_mount(se, argv[1]) != 0) {
        fprintf(stderr, "fuse_session_mount failed\n");
        fuse_session_destroy(se);
        return 1;
    }

    fprintf(stderr, "[spike] mounted at %s — now run: ls %s && cat %s/hello\n",
            argv[1], argv[1], argv[1]);

    int ret = fuse_session_loop(se);

    fuse_session_unmount(se);
    fuse_remove_signal_handlers(se);
    fuse_session_destroy(se);
    fuse_opt_free_args(&args);
    return ret;
}
