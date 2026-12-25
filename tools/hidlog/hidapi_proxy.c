/* hidapi.dll logging proxy (32-bit).
 *
 * Put this file in the folder of a program that uses hidapi.dll, after renaming the original
 * hidapi.dll to hidapi_real.dll. Every call is forwarded to the real library and logged,
 * with the bytes of each report, to hidlog.txt in the same folder. Read-only tool used to
 * learn a device protocol: it never sends anything by itself.
 */
#include <windows.h>
#include <stdio.h>
#include <stdarg.h>
#include <string.h>
#include <wchar.h>

typedef void hid_device;
struct hid_device_info {
    char *path;
    unsigned short vendor_id, product_id;
    wchar_t *serial_number;
    unsigned short release_number;
    wchar_t *manufacturer_string, *product_string;
    unsigned short usage_page, usage;
    int interface_number;
    struct hid_device_info *next;
};

static HMODULE g_self, g_real;
static INIT_ONCE g_once = INIT_ONCE_STATIC_INIT;
static CRITICAL_SECTION g_cs;
static FILE *g_log;

typedef int (__stdcall *f_init)(void);
typedef int (__stdcall *f_exit)(void);
typedef struct hid_device_info *(__stdcall *f_enum)(unsigned short, unsigned short);
typedef void (__stdcall *f_free_enum)(struct hid_device_info *);
typedef hid_device *(__stdcall *f_open)(unsigned short, unsigned short, const wchar_t *);
typedef hid_device *(__stdcall *f_open_path)(const char *);
typedef int (__stdcall *f_write)(hid_device *, const unsigned char *, size_t);
typedef int (__stdcall *f_read_to)(hid_device *, unsigned char *, size_t, int);
typedef int (__stdcall *f_read)(hid_device *, unsigned char *, size_t);
typedef int (__stdcall *f_nonblock)(hid_device *, int);
typedef int (__stdcall *f_feat_send)(hid_device *, const unsigned char *, size_t);
typedef int (__stdcall *f_feat_get)(hid_device *, unsigned char *, size_t);
typedef void (__stdcall *f_close)(hid_device *);
typedef int (__stdcall *f_str)(hid_device *, wchar_t *, size_t);
typedef int (__stdcall *f_istr)(hid_device *, int, wchar_t *, size_t);
typedef const wchar_t *(__stdcall *f_error)(hid_device *);
typedef void *(__stdcall *f_ver)(void);
typedef const char *(__stdcall *f_verstr)(void);

static f_init r_init; static f_exit r_exit; static f_enum r_enum; static f_free_enum r_free_enum;
static f_open r_open; static f_open_path r_open_path; static f_write r_write; static f_read_to r_read_to;
static f_read r_read; static f_nonblock r_nonblock; static f_feat_send r_feat_send; static f_feat_get r_feat_get;
static f_feat_get r_input_get; static f_close r_close; static f_str r_manu, r_prod, r_serial; static f_istr r_istr;
static f_error r_error; static f_ver r_ver; static f_verstr r_verstr;

static void logf_(const char *fmt, ...) {
    SYSTEMTIME t; va_list ap;
    if (!g_log) return;
    GetLocalTime(&t);
    EnterCriticalSection(&g_cs);
    fprintf(g_log, "%02d:%02d:%02d.%03d ", t.wHour, t.wMinute, t.wSecond, t.wMilliseconds);
    va_start(ap, fmt); vfprintf(g_log, fmt, ap); va_end(ap);
    fputc('\n', g_log); fflush(g_log);
    LeaveCriticalSection(&g_cs);
}

static void hex_(char *out, size_t cap, const unsigned char *p, size_t n) {
    size_t i, k = 0, m = n > 160 ? 160 : n;
    for (i = 0; i < m && k + 4 < cap; i++) k += (size_t)sprintf(out + k, "%02x ", p[i]);
    if (n > m) sprintf(out + k, "...(+%u)", (unsigned)(n - m)); else if (k) out[k - 1] = 0; else out[0] = 0;
}

#define LOAD(var, type, name) var = (type)GetProcAddress(g_real, name)

static BOOL CALLBACK init_cb(PINIT_ONCE o, PVOID p, PVOID *c) {
    char dir[MAX_PATH], path[MAX_PATH], *s;
    (void)o; (void)p; (void)c;
    InitializeCriticalSection(&g_cs);
    GetModuleFileNameA(g_self, dir, MAX_PATH);
    s = strrchr(dir, '\\'); if (s) *s = 0;
    _snprintf(path, MAX_PATH, "%s\\hidlog.txt", dir);
    g_log = fopen(path, "a");
    _snprintf(path, MAX_PATH, "%s\\hidapi_real.dll", dir);
    g_real = LoadLibraryA(path);
    logf_("=== hidlog started, real library %s ===", g_real ? "loaded" : "NOT FOUND (rename the original hidapi.dll to hidapi_real.dll)");
    if (!g_real) return TRUE;
    LOAD(r_init, f_init, "_hid_init@0"); LOAD(r_exit, f_exit, "_hid_exit@0");
    LOAD(r_enum, f_enum, "_hid_enumerate@8"); LOAD(r_free_enum, f_free_enum, "_hid_free_enumeration@4");
    LOAD(r_open, f_open, "_hid_open@12"); LOAD(r_open_path, f_open_path, "_hid_open_path@4");
    LOAD(r_write, f_write, "_hid_write@12"); LOAD(r_read_to, f_read_to, "_hid_read_timeout@16");
    LOAD(r_read, f_read, "_hid_read@12"); LOAD(r_nonblock, f_nonblock, "_hid_set_nonblocking@8");
    LOAD(r_feat_send, f_feat_send, "_hid_send_feature_report@12"); LOAD(r_feat_get, f_feat_get, "_hid_get_feature_report@12");
    LOAD(r_input_get, f_feat_get, "_hid_get_input_report@12"); LOAD(r_close, f_close, "_hid_close@4");
    LOAD(r_manu, f_str, "_hid_get_manufacturer_string@12"); LOAD(r_prod, f_str, "_hid_get_product_string@12");
    LOAD(r_serial, f_str, "_hid_get_serial_number_string@12"); LOAD(r_istr, f_istr, "_hid_get_indexed_string@16");
    LOAD(r_error, f_error, "_hid_error@4"); LOAD(r_ver, f_ver, "_hid_version@0"); LOAD(r_verstr, f_verstr, "_hid_version_str@0");
    return TRUE;
}
static void ensure(void) { InitOnceExecuteOnce(&g_once, init_cb, NULL, NULL); }

BOOL WINAPI DllMain(HINSTANCE h, DWORD why, LPVOID r) { (void)r; if (why == DLL_PROCESS_ATTACH) g_self = h; return TRUE; }

#define API(ret, name, args) __declspec(dllexport) ret __stdcall name args

API(int, hid_init, (void)) { ensure(); return r_init ? r_init() : -1; }
API(int, hid_exit, (void)) { ensure(); return r_exit ? r_exit() : -1; }

API(struct hid_device_info *, hid_enumerate, (unsigned short vid, unsigned short pid)) {
    struct hid_device_info *l, *c; ensure();
    l = r_enum ? r_enum(vid, pid) : NULL;
    for (c = l; c; c = c->next)
        if (c->vendor_id == 0x1d57 || c->vendor_id == 0x045e)
            logf_("enumerate(%04x,%04x): %04x:%04x usage=%04x/%04x if=%d path=%s", vid, pid, c->vendor_id, c->product_id, c->usage_page, c->usage, c->interface_number, c->path ? c->path : "?");
    return l;
}
API(void, hid_free_enumeration, (struct hid_device_info *d)) { ensure(); if (r_free_enum) r_free_enum(d); }
API(hid_device *, hid_open, (unsigned short v, unsigned short p, const wchar_t *s)) {
    hid_device *d; ensure(); d = r_open ? r_open(v, p, s) : NULL; logf_("open(%04x:%04x) -> %p", v, p, d); return d;
}
API(hid_device *, hid_open_path, (const char *path)) {
    hid_device *d; ensure(); d = r_open_path ? r_open_path(path) : NULL;
    logf_("open_path(%s) -> %p", path ? path : "?", d); return d;
}
API(int, hid_write, (hid_device *d, const unsigned char *data, size_t n)) {
    char b[800]; int r; ensure(); r = r_write ? r_write(d, data, n) : -1;
    hex_(b, sizeof b, data, n); logf_("WRITE        dev=%p len=%u ret=%d : %s", d, (unsigned)n, r, b); return r;
}
API(int, hid_send_feature_report, (hid_device *d, const unsigned char *data, size_t n)) {
    char b[800]; int r; ensure(); r = r_feat_send ? r_feat_send(d, data, n) : -1;
    hex_(b, sizeof b, data, n); logf_("SET_FEATURE  dev=%p len=%u ret=%d : %s", d, (unsigned)n, r, b); return r;
}
API(int, hid_get_feature_report, (hid_device *d, unsigned char *data, size_t n)) {
    char b[800]; int r; ensure(); r = r_feat_get ? r_feat_get(d, data, n) : -1;
    hex_(b, sizeof b, data, r > 0 ? (size_t)r : 1); logf_("GET_FEATURE  dev=%p req=%u ret=%d : %s", d, (unsigned)n, r, b); return r;
}
API(int, hid_get_input_report, (hid_device *d, unsigned char *data, size_t n)) {
    char b[800]; int r; ensure(); r = r_input_get ? r_input_get(d, data, n) : -1;
    hex_(b, sizeof b, data, r > 0 ? (size_t)r : 1); logf_("GET_INPUT    dev=%p req=%u ret=%d : %s", d, (unsigned)n, r, b); return r;
}
API(int, hid_read_timeout, (hid_device *d, unsigned char *data, size_t n, int ms)) {
    char b[800]; int r; ensure(); r = r_read_to ? r_read_to(d, data, n, ms) : -1;
    if (r != 0) { hex_(b, sizeof b, data, r > 0 ? (size_t)r : 1); logf_("READ         dev=%p ret=%d : %s", d, r, b); }
    return r;
}
API(int, hid_read, (hid_device *d, unsigned char *data, size_t n)) {
    char b[800]; int r; ensure(); r = r_read ? r_read(d, data, n) : -1;
    if (r != 0) { hex_(b, sizeof b, data, r > 0 ? (size_t)r : 1); logf_("READ         dev=%p ret=%d : %s", d, r, b); }
    return r;
}
API(int, hid_set_nonblocking, (hid_device *d, int v)) { ensure(); return r_nonblock ? r_nonblock(d, v) : -1; }
API(void, hid_close, (hid_device *d)) { ensure(); logf_("close(%p)", d); if (r_close) r_close(d); }
API(int, hid_get_manufacturer_string, (hid_device *d, wchar_t *s, size_t n)) { ensure(); return r_manu ? r_manu(d, s, n) : -1; }
API(int, hid_get_product_string, (hid_device *d, wchar_t *s, size_t n)) { ensure(); return r_prod ? r_prod(d, s, n) : -1; }
API(int, hid_get_serial_number_string, (hid_device *d, wchar_t *s, size_t n)) { ensure(); return r_serial ? r_serial(d, s, n) : -1; }
API(int, hid_get_indexed_string, (hid_device *d, int i, wchar_t *s, size_t n)) { ensure(); return r_istr ? r_istr(d, i, s, n) : -1; }
API(const wchar_t *, hid_error, (hid_device *d)) { ensure(); return r_error ? r_error(d) : L"proxy: no real library"; }
API(void *, hid_version, (void)) { ensure(); return r_ver ? r_ver() : NULL; }
API(const char *, hid_version_str, (void)) { ensure(); return r_verstr ? r_verstr() : "0"; }
