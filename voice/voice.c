/* Turns speech into text. Reads 16-bit mono sound at 16000 samples a second from the input until it ends, writes the text.
 * The argument is a language ("en", "de", ...) or "auto". Runs in a closed room without a network; see src/voice.rs. */
#include <whisper.h>
#include <ggml-backend.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static void quiet(enum ggml_log_level l, const char *t, void *u) { (void)u; if (l == GGML_LOG_LEVEL_ERROR) fputs(t, stderr); }
int main(int argc, char **argv) {
    enum { MOST = 16000 * 60 * 5 };
    float *s = malloc(MOST * sizeof *s); short b[4096]; size_t n = 0, k;
    if (!s) return 1;
    while (n < MOST && (k = fread(b, 2, 4096, stdin)) > 0) for (size_t i = 0; i < k && n < MOST; i++) s[n++] = b[i] / 32768.0f;
    /* the model wants more than a second of sound */
    while (n < 16000 + 1600) s[n++] = 0;
    whisper_log_set(quiet, NULL); ggml_backend_load_all_from_path("/usr/lib");
    struct whisper_context_params cp = whisper_context_default_params(); cp.use_gpu = false;
    struct whisper_context *c = whisper_init_from_file_with_params("/share/model.bin", cp);
    if (!c) { fputs("The speech model could not be opened.\n", stderr); return 1; }
    struct whisper_full_params p = whisper_full_default_params(WHISPER_SAMPLING_GREEDY);
    long cpus = sysconf(_SC_NPROCESSORS_ONLN); p.n_threads = cpus < 1 ? 1 : cpus > 8 ? 8 : cpus;
    p.language = argc > 1 ? argv[1] : "auto"; if (strcmp(p.language, "auto") && whisper_lang_id(p.language) < 0) p.language = "auto";
    p.print_progress = p.print_realtime = p.print_timestamps = p.print_special = false; p.suppress_nst = true; p.no_context = true;
    /* short sound needs only part of the model's half-minute window, which makes it several times faster */
    if (n < 16000 * 25) p.audio_ctx = (int)(n / 320) + 128 > 1500 ? 1500 : (int)(n / 320) + 128;
    if (whisper_full(c, p, s, (int)n)) { fputs("The speech could not be read.\n", stderr); return 1; }
    for (int i = 0; i < whisper_full_n_segments(c); i++) if (whisper_full_get_segment_no_speech_prob(c, i) < 0.8f) fputs(whisper_full_get_segment_text(c, i), stdout);
    fputs("\n", stdout); return 0;
}
