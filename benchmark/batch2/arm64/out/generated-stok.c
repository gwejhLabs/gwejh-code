/* ABI shared by the prelinked runtime and generated, header-free C. */
typedef long long gc_int;
typedef int gc_bool;
/* cap > len only for growable buffers made by concat/append: spare
 * capacity past len, with a tip header before data (see gw.c). Other
 * strings have cap 0. Copies share the buffer; the tip check makes
 * in-place growth safe under aliasing. cp caches the codepoint count
 * (bytes that are not UTF-8 continuation bytes, the len(str) value)
 * so len(str) is O(1); every constructor fills it, paying one scan
 * at creation instead of one per len() call. For bytes, len is the
 * byte count and cp is maintained anyway so bytes<->str views of
 * the same value stay correct. */
typedef struct { const char *data; gc_int len; gc_int cap; gc_int cp; } gc_str;
enum { GC_INT, GC_BOOL, GC_STR, GC_RANGE };
/* aux describes record elements/values (a gc_rec_desc *), else NULL. */
typedef struct { void *data; gc_int len; gc_int first; int tag; void *aux; gc_int cap; } gc_arr;
/* A record is an arena array of field slots; a map is a shared,
 * insertion-ordered string-keyed table. Both are reference values:
 * assignment and argument passing share them, mutation is visible
 * through every alias. */
typedef union gc_slot {
    gc_int i;
    double f;
    gc_bool b;
    gc_str s;
    gc_arr a;
    union gc_slot *r;
    struct gc_map *m;
    void *p;
} gc_slot;
typedef gc_slot *gc_rec;
typedef struct gc_map gc_map;
/* Growable scratch buffer (malloc, freed by gc_sb_finish) used to build
 * str/print output in one pass instead of quadratic arena concats. */
typedef struct { char *buf; gc_int len; gc_int cap; } gc_sb;
void gc_sb_init(gc_sb *);
void gc_sb_append(gc_sb *, const char *, gc_int);
void gc_sb_append_str(gc_sb *, gc_str);
gc_str gc_sb_finish(gc_sb *);
typedef struct {
    gc_str (*str_fn)(gc_rec);
    gc_bool (*eq_fn)(gc_rec, gc_rec);
    void (*str_append_fn)(gc_rec, gc_sb *);
} gc_rec_desc;
extern const char gc_file[];

void gc_cleanup(void);
void gc_init(int, char **);
extern gc_int gc_depth;
extern gc_int gc_depth_limit;
void gc_too_deep(gc_int);
static inline void gc_enter(gc_int loc) {
    if (++gc_depth > gc_depth_limit) gc_too_deep(loc);
}
static inline void gc_leave(void) { --gc_depth; }
gc_int gc_add(gc_int, gc_int, gc_int);
gc_int gc_sub(gc_int, gc_int, gc_int);
gc_int gc_mul(gc_int, gc_int, gc_int);
gc_int gc_div(gc_int, gc_int, gc_int);
gc_int gc_mod(gc_int, gc_int, gc_int);
gc_int gc_neg(gc_int, gc_int);
gc_str gc_string(const char *, gc_int);
gc_str gc_concat(gc_str, gc_str);
gc_bool gc_eq(gc_str, gc_str);
gc_str gc_from_int(gc_int);
gc_str gc_from_bool(gc_bool);
gc_int gc_strlen(gc_str);
gc_arr gc_array(gc_int, int);
gc_arr gc_range(gc_int, gc_int, gc_int);
gc_int gc_sum(gc_arr, gc_int);
gc_arr gc_cumsum(gc_arr, gc_int);
gc_int gc_min_arr(gc_arr, gc_int);
gc_int gc_max_arr(gc_arr, gc_int);
void gc_empty(gc_int);
static inline gc_int gc_min(gc_int x, gc_int y) { return x < y ? x : y; }
static inline gc_int gc_max(gc_int x, gc_int y) { return x > y ? x : y; }
void *gc_index(gc_arr, gc_int, gc_int);
gc_int gc_index_int(gc_arr, gc_int, gc_int);
void gc_print_int(gc_int);
void gc_print_bool(gc_bool);
void gc_print_str(gc_str);
void gc_print_arr(gc_arr);

/* The caller has already proved 0 <= i < a.len. Ranges take constant space. */
static inline gc_int gc_get_int(gc_arr a, gc_int i) {
    return a.tag == GC_RANGE ? a.first + i : ((gc_int *)a.data)[i];
}

/* v0.2 foundation: bytes, files, args, TCP, crypto. */
enum { GC_BYTES = 4 };
gc_arr gc_args(void);
gc_str gc_input(void);
gc_bool gc_term_raw(gc_bool);
gc_str gc_read_key(gc_int);
void gc_write_str(gc_str);
gc_str gc_env(gc_str);
void gc_exit(gc_int);
gc_int gc_now(void);
void gc_sleep_ms(gc_int);
gc_int gc_shl(gc_int, gc_int);
gc_int gc_shr(gc_int, gc_int);
gc_int gc_byte_at(gc_str, gc_int, gc_int);
gc_str gc_append_byte(gc_str, gc_int);
gc_arr gc_append(gc_arr, const void *, int);
gc_str gc_slice_bytes(gc_str, gc_int, gc_int, gc_int);
gc_arr gc_slice_arr(gc_arr, gc_int, gc_int, gc_int);
gc_int gc_parse_int(gc_str, gc_int);
gc_str gc_hex(gc_str);
gc_str gc_unhex(gc_str, gc_int);
gc_bool gc_contains(gc_str, gc_str);
gc_bool gc_starts_with(gc_str, gc_str);
gc_bool gc_ends_with(gc_str, gc_str);
gc_int gc_index_of(gc_str, gc_str);
gc_str gc_substr(gc_str, gc_int, gc_int, gc_int);
gc_str gc_read_file(gc_str, gc_int);
gc_bool gc_write_file(gc_str, gc_str, gc_int);
gc_bool gc_exists(gc_str);
gc_str gc_rand_bytes(gc_int, gc_int);
gc_int gc_tcp_connect(gc_str, gc_int);
gc_int gc_tcp_listen(gc_int);
gc_int gc_tcp_accept(gc_int);
gc_int gc_tcp_send(gc_int, gc_str);
gc_str gc_tcp_recv(gc_int, gc_int);
void gc_tcp_close(gc_int);
gc_str gc_sha256(gc_str);
gc_str gc_sha512(gc_str);
gc_str gc_hmac_sha256(gc_str, gc_str);
gc_str gc_hkdf_sha256(gc_str, gc_str, gc_str, gc_int, gc_int);
gc_str gc_aes_gcm_encrypt(gc_str, gc_str, gc_str, gc_str, gc_int);
gc_str gc_aes_gcm_decrypt(gc_str, gc_str, gc_str, gc_str, gc_int);
gc_str gc_aes_cbc_encrypt(gc_str, gc_str, gc_str, gc_int);
gc_str gc_aes_cbc_decrypt(gc_str, gc_str, gc_str, gc_int);
gc_str gc_x25519_secret(void);
gc_str gc_x25519_public(gc_str, gc_int);
gc_str gc_x25519_shared(gc_str, gc_str, gc_int);
void gc_print_bytes(gc_str);

/* v0.3: records and maps. Tags continue the array element tags. */
enum { GC_REC = 5, GC_MAP = 6, GC_ARR = 7 };
gc_rec gc_record(gc_int);
gc_map *gc_map_new(int, void *);
void gc_map_set(gc_map *, gc_str, gc_slot);
gc_slot gc_map_get(gc_map *, gc_str, gc_int);
gc_slot gc_map_get_or(gc_map *, gc_str, gc_slot);
gc_bool gc_map_has(gc_map *, gc_str);
gc_bool gc_map_del(gc_map *, gc_str);
gc_int gc_map_len(gc_map *);
gc_arr gc_map_keys(gc_map *);
gc_arr gc_map_values(gc_map *);
gc_bool gc_map_eq(gc_map *, gc_map *);
gc_str gc_map_str(gc_map *);
void gc_print_map(gc_map *);
gc_str gc_arr_str(gc_arr);
gc_bool gc_arr_eq(gc_arr, gc_arr);
gc_str gc_slot_str(gc_slot, int, void *);
void gc_slot_str_append(gc_slot, int, void *, gc_sb *);
gc_bool gc_slot_eq(gc_slot, gc_slot, int, void *);
/* Depth guards so cyclic records/maps print as ... instead of looping. */
gc_bool gc_str_enter(void);
void gc_str_leave(void);

/* v0.4: float, recoverable decrypt, atomic files, poll/timeout TCP.
 * Concurrency model is a single-threaded event loop: fd_poll with a
 * timeout, nonblocking send/recv, and now_ms deadlines. The arena and
 * shared records/maps are not thread-safe, so there are no threads. */
typedef double gc_float;
enum { GC_FLOAT = 8 };
gc_str gc_from_float(gc_float);
void gc_print_float(gc_float);
gc_float gc_float_from_int(gc_int);
gc_float gc_parse_float(gc_str, gc_int);
gc_int gc_int_from_float(gc_float, gc_int);
gc_float gc_fmod(gc_float, gc_float);
static inline gc_float gc_min_float(gc_float x, gc_float y) { return x < y ? x : y; }
static inline gc_float gc_max_float(gc_float x, gc_float y) { return x > y ? x : y; }
gc_float gc_sum_float(gc_arr, gc_int);
gc_arr gc_cumsum_float(gc_arr, gc_int);
gc_float gc_min_arr_float(gc_arr, gc_int);
gc_float gc_max_arr_float(gc_arr, gc_int);
/* Decrypt variants that never abort: [bytes] with one element on
 * success (possibly empty plaintext), [] on any failure. */
gc_arr gc_aes_gcm_decrypt_try(gc_str, gc_str, gc_str, gc_str);
gc_arr gc_aes_cbc_decrypt_try(gc_str, gc_str, gc_str);
gc_bool gc_chmod_file(gc_str, gc_int);
gc_bool gc_rename_file(gc_str, gc_str);
gc_bool gc_delete_file(gc_str);
gc_int gc_file_mode(gc_str);
gc_bool gc_make_dir(gc_str);
/* Write via a temp file in the same directory, fsync, fchmod(mode),
 * rename over the target, fsync the directory (best effort). */
gc_bool gc_write_atomic(gc_str, gc_str, gc_int);
gc_int gc_now_ms(void);
gc_int gc_tcp_connect_timeout(gc_str, gc_int, gc_int);
/* 1 = readable/acceptable, 0 = timeout, -1 = error or hangup.
 * timeout_ms < 0 waits forever, 0 returns immediately. */
gc_int gc_tcp_poll(gc_int, gc_int);
/* Per-fd readiness flags (1/0/-1 as above); write=1 polls POLLOUT. */
gc_arr gc_fd_poll(gc_arr, gc_int, gc_int);
/* Empty bytes on timeout, EOF, or error; tcp_poll distinguishes. */
gc_str gc_tcp_recv_timeout(gc_int, gc_int, gc_int);
/* Bytes actually sent (>= 0, 0 = would block), -1 on error. */
gc_int gc_tcp_send_nb(gc_int, gc_str);
gc_bool gc_tcp_set_nonblocking(gc_int, gc_bool);
gc_int gc_tcp_port(gc_int);

/* v0.5: zlib/gzip (RFC 1950/1951/1952, no external lib) and explicit
 * arena marks for long-lived event loops.
 * Compress/decompress return [bytes]: [result] on success (result may
 * be empty), [] on any failure -- corrupt input, bad checksum, bad
 * level, negative or exceeded output cap, or out of memory. They
 * never abort on bad data. Decompress takes a hard output cap
 * (anti zip-bomb); the caller chooses it, e.g. 16 MiB for a node. */
gc_arr gc_zlib_compress(gc_str, gc_int);
gc_arr gc_zlib_decompress(gc_str, gc_int);
gc_arr gc_gzip_compress(gc_str, gc_int);
gc_arr gc_gzip_decompress(gc_str, gc_int);
/* Arena marks: arena_mark() returns an opaque id; arena_reset(id)
 * frees every arena allocation made after that mark (and invalidates
 * newer marks), returning 1, or 0 for an unknown/spent id. This is
 * NOT a garbage collector: any value allocated after the mark --
 * str/bytes/array/record/map, including one stored into an older
 * record/map -- dangles after reset. Only reset when nothing
 * allocated after the mark is still reachable, e.g. at the end of an
 * event-loop iteration whose long-lived state predates the mark. */
gc_int gc_arena_mark(void);
gc_bool gc_arena_reset(gc_int);
gc_int gc_arena_used(void);

/* v0.7: FFI str conversion for generated extern wrappers. The copy
 * is scratch memory freed after the call; an embedded NUL ends the
 * string as far as C sees it. gc_from_cstr copies a returned
 * const char * into the arena (NULL becomes ""); the original is
 * never freed. */
char *gc_cstr_alloc(gc_str);
void gc_cstr_free(char *);
gc_str gc_from_cstr(const char *);

/* v0.8 stdlib (child-stdlib, integrated) */
/* gw_stdlib.h -- usulan stdlib 0.7.0 (potongan terisolasi, belum digabung).
 *
 * Konvensi mengikuti runtime yang ada:
 *  - Nilai immutable (str/array) tidak diubah di tempat; hasil selalu baru.
 *    Record/map adalah referensi bersama (Json, Rng, TestCtx bisa berubah).
 *  - Error dari INPUT LUAR tidak abort. Pola recoverable sama seperti
 *    gc_aes_gcm_decrypt_try / gc_zlib_*: hasil dibungkus array [T] dengan
 *    1 elemen = sukses, 0 elemen = gagal (input jelek / batas terlampaui).
 *    Di .gw itu terbaca sebagai [str], [int], [Json], [[int]] dsb.
 *  - Fungsi "total" (trim/lower/path/find/math) tidak punya wrapper karena
 *    terdefinisi untuk semua input dan keluarannya tidak lebih besar dari
 *    masukan yang sudah ada di memori; kegagalan alokasi arena tetap R004
 *    fatal seperti seluruh runtime.
 *  - Semua batas di bawah adalah kebijakan anti-DoS untuk data luar
 *    (pesan WA, JSON API, file konfigurasi), bukan batas bahasa.
 *
 * Integrasi: salin deklarasi ini ke gw.h dan badan gw_stdlib.c ke gw.c.
 * Di gw.c, helper lokal std_width()/std_view() bisa diganti width()/
 * make_str()/arena_copy() yang sudah ada di sana (di sini diduplikasi
 * karena static, tidak diekspor).
 */




/* ---- batas (byte kecuali disebut lain) ---- */
#define GC_STD_MAX_TEXT      (16LL * 1024 * 1024) /* split/join/replace/format */
#define GC_STD_MAX_PARTS     100000LL             /* hasil split */
#define GC_STD_MAX_REPLACE   1000000LL            /* jumlah penggantian */
#define GC_STD_MAX_SORT      4000000LL            /* elemen sort/shuffle/unique */
#define GC_STD_MAX_UNIQUE    100000LL             /* unique O(n^2) */
#define GC_STD_MAX_JSON_IN   (4LL * 1024 * 1024)  /* byte dokumen JSON */
#define GC_STD_MAX_JSON_OUT  (8LL * 1024 * 1024)  /* byte hasil stringify */
#define GC_STD_MAX_JSON_DEPTH 64LL                /* sarang []/{} */
#define GC_STD_MAX_JSON_NODES 200000LL            /* total nilai dalam dokumen */
#define GC_STD_MAX_JSON_STR  (1024LL * 1024)      /* satu string/kunci JSON */
#define GC_STD_MAX_FMT_WIDTH 10000LL              /* lebar padding format */
#define GC_STD_MAX_REPEAT    (4LL * 1024 * 1024)  /* hasil str_repeat */

/* ================= teks ================= */
/* ASCII saja: byte >= 0x80 (UTF-8) tidak diubah. Trim = " \t\r\n\v\f". */
gc_str gc_trim(gc_str s);
gc_str gc_trim_left(gc_str s);
gc_str gc_trim_right(gc_str s);
gc_str gc_trim_chars(gc_str s, gc_str cutset); /* buang byte di cutset, dua sisi */
gc_str gc_lower(gc_str s);
gc_str gc_upper(gc_str s);

/* split: sukses selalu >= 1 bagian, jadi [] berarti error (sep kosong,
 * input > GC_STD_MAX_TEXT, atau bagian > GC_STD_MAX_PARTS).
 * split("a,,b", ",") = ["a","","b"]; split("", ",") = [""].
 * max_parts <= 0 = tanpa batas khusus (tetap kena GC_STD_MAX_PARTS);
 * sisa teks masuk bagian terakhir. */
gc_arr gc_split(gc_str s, gc_str sep);
gc_arr gc_split_limit(gc_str s, gc_str sep, gc_int max_parts);
/* Pisah pada run whitespace ASCII, bagian kosong dibuang (parsing perintah).
 * [] bisa berarti input kosong/whitespace saja ATAU batas terlampaui. */
gc_arr gc_split_ws(gc_str s);

/* [str]: 0 elemen bila hasil > GC_STD_MAX_TEXT. parts harus [str]. */
gc_arr gc_join_try(gc_arr parts, gc_str sep);
/* [str]: from kosong / hasil terlalu besar / penggantian > batas = [].
 * max_count < 0 = semua. Tidak tumpang tindih, kiri ke kanan. */
gc_arr gc_replace_try(gc_str s, gc_str from, gc_str to, gc_int max_count);
gc_int gc_count_substr(gc_str s, gc_str part); /* part kosong -> 0 */
/* [str]: n < 0 atau hasil > GC_STD_MAX_REPEAT = []. */
gc_arr gc_str_repeat_try(gc_str s, gc_int n);

/* Parse recoverable (versi gc_parse_int/gc_parse_float yang ada abort).
 * parse_int_try: [int], terima tanda +/-, tanpa spasi, seluruh teks angka.
 * parse_float_try: [float], menolak spasi, inf/nan tertulis, overflow. */
gc_arr gc_parse_int_try(gc_str s);
gc_arr gc_parse_float_try(gc_str s);

/* Format aman, BUKAN printf: tidak ada %n/%s liar.
 *   {}        argumen berikutnya (args: [str], stringify dulu pakai str(x))
 *   {<10} {>10} {^10}   rata kiri/kanan/tengah, lebar dalam codepoint
 *   {0>5}     padding nol di kiri (fill satu byte ASCII selain {} digit)
 *   {{  }}    kurung kurawal literal
 * Jumlah {} harus sama persis dengan len(args); lebar > batas, kurung
 * tak berpasangan, atau hasil > GC_STD_MAX_TEXT -> [].
 * Varian map: {nama} dari {str:str}; nama tak dikenal -> []. */
gc_arr gc_format_try(gc_str fmt, gc_arr args);
gc_arr gc_format_map_try(gc_str fmt, gc_map *args);

/* ================= array generik ================= */
/* Bekerja untuk tag INT/FLOAT/BOOL/STR/BYTES/RANGE; range dimaterialisasi
 * (karena itu ada batas elemen). REC/MAP/ARR tidak punya urutan total:
 * sort_try mengembalikan [] untuk tag itu. Sort stabil, naik; str/bytes
 * urutan byte leksikografis; float: NaN ditaruh paling akhir.
 * Hasil [[T]]: 1 elemen = array hasil, 0 = error. */
gc_arr gc_sort_try(gc_arr a);
gc_arr gc_reverse_try(gc_arr a);
gc_arr gc_unique_try(gc_arr a); /* buang duplikat, urutan pertama dipertahankan */
/* find/contains total: -1/false bila tidak ada ATAU tag elem tidak cocok.
 * elem dibaca sesuai tag array (slot yang sama seperti isi array).
 * Kesamaan memakai gc_slot_eq (rekursif untuk arr/rec/map; nilai siklik
 * sangat dalam tetap kena guard R010 runtime). */
gc_int gc_arr_find(gc_arr a, gc_slot elem, int elem_tag);
gc_bool gc_arr_contains(gc_arr a, gc_slot elem, int elem_tag);
gc_int gc_arr_count(gc_arr a, gc_slot elem, int elem_tag);

/* ================= JSON =================
 * Representasi yang cocok tipe statis Gwejh: satu record rekursif,
 * pola yang sama seperti record Node { kids: [Node], attrs: {str:str} }:
 *
 *   record Json { kind: int, b: bool, i: int, f: float, s: str,
 *                 arr: [Json], obj: {str: Json} }
 *   // kind: 0 null, 1 bool, 2 int, 3 float, 4 str, 5 array, 6 object
 *
 * Hanya field sesuai kind yang bermakna. Di C, Json = gc_rec 7 slot
 * dengan urutan persis di atas; arr bertag GC_REC, obj map bertag GC_REC.
 * Karena record/map referensi bersama, Json bisa siklik bila program
 * menyisipkan Json ke dalam dirinya; stringify menjaga kedalaman.
 * Alternatif json_get_str(doc,"x") tanpa nilai dinamis ditolak: kunci
 * bersarang/array campuran tetap butuh nilai dinamis, dan Json di atas
 * memberi itu tanpa tipe baru di bahasa. Akses aman lewat *_or/get/at.
 */
enum { GC_JSON_NULL = 0, GC_JSON_BOOL = 1, GC_JSON_INT = 2,
       GC_JSON_FLOAT = 3, GC_JSON_STR = 4, GC_JSON_ARR = 5, GC_JSON_OBJ = 6 };
enum { GC_JSON_SLOTS = 7 };

gc_rec gc_json_null(void);
gc_rec gc_json_bool(gc_bool v);
gc_rec gc_json_int(gc_int v);
gc_rec gc_json_float(gc_float v);
gc_rec gc_json_str(gc_str v);
gc_rec gc_json_array(void);  /* kosong; isi dengan gc_json_push */
gc_rec gc_json_object(void); /* kosong; isi dengan gc_json_set */
/* false bila bukan array/object atau batas node terlampaui. */
gc_bool gc_json_push(gc_rec arr, gc_rec value);
gc_bool gc_json_set(gc_rec obj, gc_str key, gc_rec value);

gc_int gc_json_kind(gc_rec j); /* -1 bila NULL */
gc_bool gc_json_is_null(gc_rec j);
gc_str gc_json_as_str_or(gc_rec j, gc_str fallback);
gc_int gc_json_as_int_or(gc_rec j, gc_int fallback);   /* float dibulatkan ke nol bila muat */
gc_float gc_json_as_float_or(gc_rec j, gc_float fallback); /* int naik ke float */
gc_bool gc_json_as_bool_or(gc_rec j, gc_bool fallback);
gc_arr gc_json_get(gc_rec obj, gc_str key); /* [Json], [] = bukan object/kunci tak ada */
gc_arr gc_json_at(gc_rec arr, gc_int index); /* [Json], [] = bukan array/di luar jangkau */
gc_int gc_json_len(gc_rec j);  /* elemen array/object, -1 untuk tipe lain */
gc_arr gc_json_keys(gc_rec j); /* [str] urutan sisipan; [] bila bukan object */

/* Parse ketat RFC 8259 berbatas: input/depth/node/string di atas,
 * tolak angka leading-zero, NaN/Inf, kontrol tak ter-escape dalam string,
 * surrogate \u yatim, UTF-8 tidak valid, sampah sesudah dokumen.
 * Angka bulat yang muat i64 -> kind int, selain itu float (overflow
 * float -> error). Kunci duplikat: yang terakhir menang.
 * Hasil [Json]: [] = dokumen tidak valid/terlalu besar. */
gc_arr gc_json_parse(gc_str text);
/* [str]: [] bila NaN/Inf di dalam, UTF-8 string tidak valid, kedalaman
 * > batas (termasuk siklik), node/output melebihi batas. */
gc_arr gc_json_stringify_try(gc_rec j);
/* [str] string JSON ter-quote+escape saja, untuk merakit manual. */
gc_arr gc_json_quote_try(gc_str s);

/* ================= tanggal/waktu =================
 * Record usulan:
 *   record DateTime { year: int, month: int, day: int, hour: int,
 *                     minute: int, second: int, weekday: int, yearday: int }
 * weekday 0=Minggu..6=Sabtu, yearday 1..366. Kalender Gregorian proleptik,
 * tanpa timezone database: offset tetap menit dari UTC (-720..840,
 * mis. WIB = 420). Epoch detik boleh negatif.
 */
enum { GC_DATETIME_SLOTS = 8 };
gc_arr gc_date_parts_try(gc_int epoch_sec, gc_int offset_min); /* [DateTime] */
/* [int] epoch; validasi tanggal nyata (termasuk kabisat) dan jam. */
gc_arr gc_epoch_from_parts(gc_int year, gc_int month, gc_int day,
                           gc_int hour, gc_int minute, gc_int second,
                           gc_int offset_min);
/* [str] "2026-12-29T23:34:59+07:00"; tahun di luar 1..9999 -> []. */
gc_arr gc_iso8601_try(gc_int epoch_sec, gc_int offset_min);
/* [str] format terbatas: %Y %m %d %H %M %S %z %% saja, lain -> []. */
gc_arr gc_date_format_try(gc_int epoch_sec, gc_int offset_min, gc_str fmt);
gc_str gc_duration_str(gc_int seconds); /* "2d 03:04:05", "-00:01:30" */

/* ================= math ================= */
/* Domain error float = NaN (IEEE), tidak abort. Perlu -lm saat link
 * (runtime sudah memakai fmod dari math.h). */
gc_float gc_sqrt(gc_float x);
gc_float gc_pow(gc_float x, gc_float y);
gc_float gc_exp(gc_float x);
gc_float gc_log(gc_float x);   /* natural */
gc_float gc_log10(gc_float x);
gc_float gc_sin(gc_float x);
gc_float gc_cos(gc_float x);
gc_float gc_tan(gc_float x);
gc_float gc_asin(gc_float x);
gc_float gc_acos(gc_float x);
gc_float gc_atan(gc_float x);
gc_float gc_atan2(gc_float y, gc_float x);
gc_float gc_floor(gc_float x);
gc_float gc_ceil(gc_float x);
gc_float gc_round(gc_float x); /* setengah menjauhi nol */
gc_float gc_trunc(gc_float x);
gc_float gc_fabs(gc_float x);
gc_float gc_hypot(gc_float x, gc_float y);
gc_bool gc_is_nan(gc_float x);
gc_bool gc_is_inf(gc_float x);
gc_bool gc_is_finite(gc_float x);
gc_float gc_clamp_float(gc_float x, gc_float lo, gc_float hi);
gc_int gc_clamp_int(gc_int x, gc_int lo, gc_int hi);
gc_int gc_abs_int(gc_int x); /* LLONG_MIN tetap LLONG_MIN (tidak muat) */
gc_int gc_gcd(gc_int a, gc_int b);        /* >= 0; gcd(0,0)=0 */
gc_arr gc_lcm_try(gc_int a, gc_int b);    /* [int], [] bila overflow */
gc_arr gc_pow_int_try(gc_int base, gc_int exp); /* [int], exp<0/overflow -> [] */

/* ================= random ================= */
/* Kriptografis (getrandom//dev/urandom), tanpa bias modulo (rejection
 * sampling). rand_int inklusif dua ujung: rand_int(1,6) dadu.
 * [int]/[float]: [] bila lo>hi atau sumber entropi gagal. */
gc_arr gc_rand_int_try(gc_int lo, gc_int hi);
gc_arr gc_rand_float_try(void); /* [0,1), 53 bit */
/* [[T]] salinan teracak Fisher-Yates; batas GC_STD_MAX_SORT. */
gc_arr gc_shuffle_try(gc_arr a);
/* [T] satu elemen acak; [] bila array kosong. Tag hasil = tag elemen. */
gc_arr gc_choice_try(gc_arr a);

/* PRNG deterministik untuk game/tes (splitmix64), BUKAN kriptografis.
 * Record usulan: record Rng { state: int } -- state berubah tiap tarik. */
gc_rec gc_rng_new(gc_int seed);
gc_arr gc_rng_int(gc_rec rng, gc_int lo, gc_int hi); /* [int] inklusif */
gc_float gc_rng_float(gc_rec rng);                   /* [0,1) */

/* ================= path (leksikal, tanpa akses FS) ================= */
gc_bool gc_path_valid(gc_str p); /* false bila ada byte NUL */
gc_str gc_path_join(gc_str a, gc_str b); /* b absolut menggantikan a */
gc_str gc_path_basename(gc_str p);       /* "a/b.txt"->"b.txt", "/"->"/" */
gc_str gc_path_dirname(gc_str p);        /* "a/b"->"a", "b"->".", "/b"->"/" */
gc_str gc_path_ext(gc_str p);            /* "a.tar.gz"->".gz", ".git"->"" */
gc_str gc_path_stem(gc_str p);           /* "a/b.txt"->"b" */
/* Normalisasi "." dan ".." secara leksikal; ".." relatif di awal
 * dipertahankan, di root absolut dibuang. BUKAN sandbox: symlink tidak
 * diperiksa. Untuk menyajikan file pakai gc_path_is_within sesudahnya. */
gc_str gc_path_clean(gc_str p);
gc_bool gc_path_is_absolute(gc_str p);
gc_bool gc_path_is_within(gc_str base, gc_str p); /* leksikal, sesudah clean */

/* ================= assert / tes ================= */
/* assert yang gagal mencetak lokasi (format sama fail() runtime) + pesan,
 * lalu exit(1). Untuk invariant program, bukan validasi input luar. */
void gc_assert(gc_bool cond, gc_str msg, gc_int loc);
void gc_assert_eq_slot(gc_slot a, gc_slot b, int tag, void *aux,
                       gc_str msg, gc_int loc);
/* Harness tes lunak di dalam .gw:
 *   record TestCtx { passed: int, failed: int }
 * check mencetak "ok - nama" / "FAIL - nama"; done mencetak ringkasan
 * dan mengembalikan jumlah gagal (cocok jadi kode exit). */
gc_rec gc_test_new(void);
void gc_test_check(gc_rec ctx, gc_bool cond, gc_str name);
gc_int gc_test_done(gc_rec ctx);




/* ---- Proposed Gwejh builtins (glue; paste decls into runtime/gw.h) ----
 *
 *   regex_match(pattern, text, flags)            -> bool
 *   regex_find(pattern, text, flags)             -> [str]   [] if none,
 *        else [full, group1, ...]; non-participating group = ""
 *   regex_find_all(pattern, text, flags)         -> [[str]] one inner
 *        [full, group1, ...] per match
 *   regex_replace(pattern, text, repl, flags)    -> str
 *   regex_split(pattern, text, flags)            -> [str]
 *   regex_valid(pattern, flags)                  -> [str]   [] if valid,
 *        else [error message]
 *
 * None of these abort on a bad pattern (patterns often come from user
 * input, e.g. bot commands; same precedent as zlib/decrypt_try returning
 * []): invalid pattern or limit exceeded gives false / [] / unchanged
 * text / [text]. Call regex_valid first when the distinction matters.
 * flags is "" for none, or any combination of "i", "m", "s".
 * gw.h must be included before this header. */
gc_bool gc_regex_match(gc_str pattern, gc_str text, gc_str flags);
gc_arr gc_regex_find(gc_str pattern, gc_str text, gc_str flags);
gc_arr gc_regex_find_all(gc_str pattern, gc_str text, gc_str flags);
gc_str gc_regex_replace(gc_str pattern, gc_str text, gc_str replacement,
                        gc_str flags);
gc_arr gc_regex_split(gc_str pattern, gc_str text, gc_str flags);
gc_arr gc_regex_valid(gc_str pattern, gc_str flags);

/* v0.8 optional/result/enum + stdlib wrappers */
enum { GC_FUNC = 9 };
gc_arr gc_opt_none(int, void *);
gc_arr gc_opt_some(const void *, int, void *);
gc_arr gc_result_ok(const void *, int, void *);
gc_arr gc_result_err(const void *, int, void *);
gc_str gc_enum_str(gc_int, gc_str *, gc_int);
gc_str gc_opt_str(gc_arr, int, void *);
gc_str gc_result_str(gc_arr, int, void *, int, void *);
gc_arr gc_opt_field(gc_arr, gc_int, int, void *);
gc_str gc_char_at(gc_str, gc_int, gc_int);
gc_str gc_slice_str(gc_str, gc_int, gc_int);
gc_arr gc_concat_arr(gc_arr, gc_arr);
gc_arr gc_first(gc_arr, int, void *);
gc_arr gc_last(gc_arr, int, void *);
gc_slot gc_get_or(gc_arr, gc_int, gc_slot, int);
gc_slot gc_choice(gc_arr, gc_int);
gc_str gc_join(gc_arr, gc_str, gc_int);
gc_str gc_replace(gc_str, gc_str, gc_str, gc_int);
gc_str gc_repeat(gc_str, gc_int, gc_int);
gc_str gc_pad_start(gc_str, gc_int, gc_str);
gc_str gc_pad_end(gc_str, gc_int, gc_str);
gc_arr gc_sort(gc_arr, gc_int);
gc_arr gc_reverse(gc_arr, gc_int);
gc_arr gc_unique(gc_arr, gc_int);
gc_arr gc_shuffle(gc_arr, gc_int);
gc_int gc_rand_int(gc_int, gc_int, gc_int);
gc_float gc_rand_float(void);
gc_bool gc_parse_bool(gc_str, gc_int);
gc_str gc_input_prompt(gc_str);
gc_bool gc_map_clear(gc_map *);
gc_map *gc_map_merge(gc_map *, gc_map *);
gc_int gc_wall_ms(void);
gc_str gc_format_wib(gc_int);
gc_arr gc_date_parts_wib(gc_int);
gc_arr gc_parse_date(gc_str);
gc_bool gc_json_valid(gc_str);
gc_str gc_json_get_str(gc_str, gc_str, gc_str);
gc_int gc_json_get_int(gc_str, gc_str, gc_int);
gc_float gc_json_get_float(gc_str, gc_str, gc_float);
gc_bool gc_json_get_bool(gc_str, gc_str, gc_bool);
gc_arr gc_json_keys_text(gc_str);
gc_int gc_json_len_text(gc_str);
gc_str gc_json_escape(gc_str);
gc_str gc_json_stringify(gc_rec);
gc_str gc_json_stringify_slot(gc_slot, int, void *);
gc_str gc_base64_encode(gc_str);
gc_arr gc_base64_decode(gc_str);
gc_str gc_url_encode(gc_str);
gc_str gc_url_decode(gc_str);
gc_int gc_crc32(gc_str);
gc_str gc_sha1(gc_str);
gc_str gc_md5(gc_str);
gc_str gc_env_get(gc_str, gc_str);
gc_bool gc_env_has(gc_str);
gc_bool gc_env_set(gc_str, gc_str);
gc_str gc_cwd(void);
gc_str gc_home_dir(void);
gc_str gc_temp_dir(void);
gc_arr gc_list_dir(gc_str);
gc_bool gc_is_dir(gc_str);
gc_bool gc_is_file(gc_str);
gc_arr gc_file_size(gc_str);
gc_bool gc_copy_file(gc_str, gc_str);
gc_rec gc_run_cmd(gc_arr, gc_str, gc_int, gc_int);

const char gc_file[] = "\163\164\157\153\056\147\167";
static gc_str gw_rec_str_Json(gc_rec gw_r);
static gc_bool gw_rec_eq_Json(gc_rec gw_a, gc_rec gw_b);
static void gw_rec_append_Json(gc_rec gw_r, gc_sb *gw_sb);
static const gc_rec_desc gw_desc_Json = {gw_rec_str_Json, gw_rec_eq_Json, gw_rec_append_Json};
static gc_str gw_rec_str_DateTime(gc_rec gw_r);
static gc_bool gw_rec_eq_DateTime(gc_rec gw_a, gc_rec gw_b);
static void gw_rec_append_DateTime(gc_rec gw_r, gc_sb *gw_sb);
static const gc_rec_desc gw_desc_DateTime = {gw_rec_str_DateTime, gw_rec_eq_DateTime, gw_rec_append_DateTime};
static gc_str gw_rec_str_TestCtx(gc_rec gw_r);
static gc_bool gw_rec_eq_TestCtx(gc_rec gw_a, gc_rec gw_b);
static void gw_rec_append_TestCtx(gc_rec gw_r, gc_sb *gw_sb);
static const gc_rec_desc gw_desc_TestCtx = {gw_rec_str_TestCtx, gw_rec_eq_TestCtx, gw_rec_append_TestCtx};

static void gw_rec_append_Json(gc_rec gw_r, gc_sb *gw_sb) {
    if (!gc_str_enter()) { gc_sb_append(gw_sb, "...", 3); return; }
    gc_sb_append(gw_sb, "\112\163\157\156\173", 5);
    gc_sb_append(gw_sb, "\153\151\156\144\072\040", 6);
    gc_slot_str_append(gw_r[0], GC_INT, 0, gw_sb);
    gc_sb_append(gw_sb, "\054\040\142\072\040", 5);
    gc_slot_str_append(gw_r[1], GC_BOOL, 0, gw_sb);
    gc_sb_append(gw_sb, "\054\040\151\072\040", 5);
    gc_slot_str_append(gw_r[2], GC_INT, 0, gw_sb);
    gc_sb_append(gw_sb, "\054\040\146\072\040", 5);
    gc_slot_str_append(gw_r[3], GC_FLOAT, 0, gw_sb);
    gc_sb_append(gw_sb, "\054\040\163\072\040", 5);
    gc_slot_str_append(gw_r[4], GC_STR, 0, gw_sb);
    gc_sb_append(gw_sb, "\054\040\141\162\162\072\040", 7);
    gc_slot_str_append(gw_r[5], GC_ARR, 0, gw_sb);
    gc_sb_append(gw_sb, "\054\040\157\142\152\072\040", 7);
    gc_slot_str_append(gw_r[6], GC_MAP, 0, gw_sb);
    gc_sb_append(gw_sb, "}", 1);
    gc_str_leave();
}
static gc_str gw_rec_str_Json(gc_rec gw_r) {
    gc_sb gw_sb;
    gc_sb_init(&gw_sb);
    gw_rec_append_Json(gw_r, &gw_sb);
    return gc_sb_finish(&gw_sb);
}
static gc_bool gw_rec_eq_Json(gc_rec gw_a, gc_rec gw_b) {
    if (gw_a == gw_b) return 1;
    return gc_slot_eq(gw_a[0], gw_b[0], GC_INT, 0) && gc_slot_eq(gw_a[1], gw_b[1], GC_BOOL, 0) && gc_slot_eq(gw_a[2], gw_b[2], GC_INT, 0) && gc_slot_eq(gw_a[3], gw_b[3], GC_FLOAT, 0) && gc_slot_eq(gw_a[4], gw_b[4], GC_STR, 0) && gc_slot_eq(gw_a[5], gw_b[5], GC_ARR, 0) && gc_slot_eq(gw_a[6], gw_b[6], GC_MAP, 0);
}

static void gw_rec_append_DateTime(gc_rec gw_r, gc_sb *gw_sb) {
    if (!gc_str_enter()) { gc_sb_append(gw_sb, "...", 3); return; }
    gc_sb_append(gw_sb, "\104\141\164\145\124\151\155\145\173", 9);
    gc_sb_append(gw_sb, "\171\145\141\162\072\040", 6);
    gc_slot_str_append(gw_r[0], GC_INT, 0, gw_sb);
    gc_sb_append(gw_sb, "\054\040\155\157\156\164\150\072\040", 9);
    gc_slot_str_append(gw_r[1], GC_INT, 0, gw_sb);
    gc_sb_append(gw_sb, "\054\040\144\141\171\072\040", 7);
    gc_slot_str_append(gw_r[2], GC_INT, 0, gw_sb);
    gc_sb_append(gw_sb, "\054\040\150\157\165\162\072\040", 8);
    gc_slot_str_append(gw_r[3], GC_INT, 0, gw_sb);
    gc_sb_append(gw_sb, "\054\040\155\151\156\165\164\145\072\040", 10);
    gc_slot_str_append(gw_r[4], GC_INT, 0, gw_sb);
    gc_sb_append(gw_sb, "\054\040\163\145\143\157\156\144\072\040", 10);
    gc_slot_str_append(gw_r[5], GC_INT, 0, gw_sb);
    gc_sb_append(gw_sb, "\054\040\167\145\145\153\144\141\171\072\040", 11);
    gc_slot_str_append(gw_r[6], GC_INT, 0, gw_sb);
    gc_sb_append(gw_sb, "\054\040\171\145\141\162\144\141\171\072\040", 11);
    gc_slot_str_append(gw_r[7], GC_INT, 0, gw_sb);
    gc_sb_append(gw_sb, "}", 1);
    gc_str_leave();
}
static gc_str gw_rec_str_DateTime(gc_rec gw_r) {
    gc_sb gw_sb;
    gc_sb_init(&gw_sb);
    gw_rec_append_DateTime(gw_r, &gw_sb);
    return gc_sb_finish(&gw_sb);
}
static gc_bool gw_rec_eq_DateTime(gc_rec gw_a, gc_rec gw_b) {
    if (gw_a == gw_b) return 1;
    return gc_slot_eq(gw_a[0], gw_b[0], GC_INT, 0) && gc_slot_eq(gw_a[1], gw_b[1], GC_INT, 0) && gc_slot_eq(gw_a[2], gw_b[2], GC_INT, 0) && gc_slot_eq(gw_a[3], gw_b[3], GC_INT, 0) && gc_slot_eq(gw_a[4], gw_b[4], GC_INT, 0) && gc_slot_eq(gw_a[5], gw_b[5], GC_INT, 0) && gc_slot_eq(gw_a[6], gw_b[6], GC_INT, 0) && gc_slot_eq(gw_a[7], gw_b[7], GC_INT, 0);
}

static void gw_rec_append_TestCtx(gc_rec gw_r, gc_sb *gw_sb) {
    if (!gc_str_enter()) { gc_sb_append(gw_sb, "...", 3); return; }
    gc_sb_append(gw_sb, "\124\145\163\164\103\164\170\173", 8);
    gc_sb_append(gw_sb, "\160\141\163\163\145\144\072\040", 8);
    gc_slot_str_append(gw_r[0], GC_INT, 0, gw_sb);
    gc_sb_append(gw_sb, "\054\040\146\141\151\154\145\144\072\040", 10);
    gc_slot_str_append(gw_r[1], GC_INT, 0, gw_sb);
    gc_sb_append(gw_sb, "}", 1);
    gc_str_leave();
}
static gc_str gw_rec_str_TestCtx(gc_rec gw_r) {
    gc_sb gw_sb;
    gc_sb_init(&gw_sb);
    gw_rec_append_TestCtx(gw_r, &gw_sb);
    return gc_sb_finish(&gw_sb);
}
static gc_bool gw_rec_eq_TestCtx(gc_rec gw_a, gc_rec gw_b) {
    if (gw_a == gw_b) return 1;
    return gc_slot_eq(gw_a[0], gw_b[0], GC_INT, 0) && gc_slot_eq(gw_a[1], gw_b[1], GC_INT, 0);
}
static void gw_f_main(void);

static void gw_f_main(void) {
    static gc_int gw_t_0_data[] = {18LL, -5LL, -4LL, 8LL, -11LL};
    gc_arr gw_t_0 = {gw_t_0_data, 5, 0, GC_INT, 0, 0};
    gc_arr gw_v_mutasi = gw_t_0;
    gc_arr gw_t_1 = gw_v_mutasi;
    gc_int gw_v_sisa = gc_sum(gw_t_1, 12884901900);
    gc_int gw_t_2 = 0;
    gc_arr gw_t_3 = gw_v_mutasi;
    for (gc_int gw_t_4 = 0; gw_t_4 < gw_t_3.len; ++gw_t_4) {
        gc_int gw_v_x = gc_get_int(gw_t_3, gw_t_4);
        gc_int gw_t_5 = gw_v_x;
        gc_int gw_t_6 = 0LL;
        if (!((gw_t_5 < gw_t_6))) continue;
        gc_int gw_t_7 = gw_v_x;
        gc_int gw_t_8 = gc_neg(gw_t_7, 17179869203);
        gw_t_2 = gc_add(gw_t_2, gw_t_8, 17179869199);
    }
    gc_int gw_v_terjual = gw_t_2;
    gc_int gw_t_9 = gw_v_sisa;
    gc_int gw_t_10 = 10LL;
    gc_int gw_t_11;
    if ((gw_t_9 < gw_t_10)) {
        gc_int gw_t_12 = 20LL;
        gc_int gw_t_13 = gw_v_sisa;
        gw_t_11 = gc_sub(gw_t_12, gw_t_13, 30064771100);
    }
    else {
        gw_t_11 = 0LL;
    }
    gc_int gw_v_pesan = gw_t_11;
    gc_str gw_t_14 = gc_string("\124\145\162\152\165\141\154\072\040", 9);
    gc_int gw_t_15 = gw_v_terjual;
    gc_str gw_t_16 = gc_from_int(gw_t_15);
    gc_str gw_t_17 = gc_concat(gw_t_14, gw_t_16);
    (void)(gc_print_str(gc_concat(gc_string("", 0), gw_t_17)));
    gc_str gw_t_18 = gc_string("\123\151\163\141\040\163\164\157\153\072\040", 11);
    gc_int gw_t_19 = gw_v_sisa;
    gc_str gw_t_20 = gc_from_int(gw_t_19);
    gc_str gw_t_21 = gc_concat(gw_t_18, gw_t_20);
    (void)(gc_print_str(gc_concat(gc_string("", 0), gw_t_21)));
    gc_str gw_t_22 = gc_string("\120\145\163\141\156\040\154\141\147\151\072\040", 12);
    gc_int gw_t_23 = gw_v_pesan;
    gc_str gw_t_24 = gc_from_int(gw_t_23);
    gc_str gw_t_25 = gc_concat(gw_t_22, gw_t_24);
    (void)(gc_print_str(gc_concat(gc_string("", 0), gw_t_25)));
}

int main(int argc, char **argv) {
    gc_init(argc, argv);
    gw_f_main();
    gc_cleanup();
    return 0;
}
