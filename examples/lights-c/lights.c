/* Logs what the card reader does. Shows how to write a plugin in C, listen to `nfc`, and take part in
   answering commands.

   Build it with build.bat. */

#include <stdio.h>
#include <stdint.h>

/* What the plugin is: the header puts it into what the DLL says of itself, which sins reads
   from the file. */
#define SINS_PLUGIN_NAME "lights"
#define SINS_PLUGIN_VERSION "0.1.0"

#include "sins_plugin.h"

static sins_ctx *sins;
static int show_light;

/* State subscribers (`sins_state_subscribe`) run asynchronously on a thread of this plugin, so they
   may take their time without blocking anyone else. A real plugin would talk to an LED strip here. */
static void on_led(
        void *user_data, uint32_t source_id, const char *source_name, uint64_t conn,
        const char *label, const uint8_t *rgb, size_t len, const uint8_t *value, size_t value_len,
        int32_t changed)
{
    char text[64];

    (void) user_data;
    (void) source_id;
    (void) source_name;
    (void) conn;
    (void) label;
    (void) value;
    (void) value_len;
    (void) changed;
    if (show_light && rgb != NULL && len == 3) {
        snprintf(text, sizeof(text), "reader light #%02x%02x%02x", rgb[0], rgb[1], rgb[2]);
        sins_log(sins, text);
    }
}

static void on_card(
        void *user_data, uint32_t source_id, const char *source_name, uint64_t conn,
        const char *label, const uint8_t *card, size_t len, const uint8_t *value, size_t value_len,
        int32_t changed)
{
    /* The same function listens to both states; user_data tells them apart. */
    (void) source_id;
    (void) source_name;
    (void) conn;
    (void) label;
    (void) len;
    (void) value;
    (void) value_len;
    (void) changed;
    if (card != NULL) {
        sins_log(sins, (const char *) user_data);
    }
}

/* Advanced: `sins_on_command` runs synchronously on the mux worker thread, so it must return
   quickly (slow handlers >= 50 ms are logged by plugin name, and handlers stalling > 1.5 s are
   disabled until the plugin restarts). Most plugins only need `sins_state_set` / `sins_state_subscribe`. */
static int32_t on_command(void *user_data, sins_command *cmd)
{
    const char *version = (const char *) user_data;

    if (cmd->opcode != 0x030 || version[0] == '\0') {
        return SINS_HOOK_CONTINUE;
    }

    sins_reply(cmd, version, strlen(version));

    return SINS_HOOK_STOP;
}

static HRESULT init(void *user_data, sins_ctx *ctx)
{
    static char version[32];
    sins_interface *nfc;
    sins_interface *mux;

    (void) user_data;
    sins = ctx;
    show_light = sins_setting_bool(ctx, "show_light", 1);
    sins_setting_string(ctx, "fw_version", "", version, sizeof(version));
    nfc = sins_resolve_service(ctx, "nfc");
    mux = sins_resolve_service(ctx, "mux.nfc");

    if (nfc == NULL || mux == NULL) {
        return E_FAIL;
    }

    sins_state *led = sins_get_state(nfc, "nfc.led.changed");
    sins_state *detected = sins_get_state(nfc, "nfc.card.detected");
    sins_state *removed = sins_get_state(nfc, "nfc.card.removed");
    if (led == NULL || detected == NULL || removed == NULL) {
        return E_FAIL;
    }
    sins_state_subscribe(led, on_led, NULL, NULL);
    sins_state_subscribe(detected, on_card, "card detected", NULL);
    sins_state_subscribe(removed, on_card, "card removed", NULL);
    sins_on_command(mux, on_command, version);

    return S_OK;
}

/* What the plugin uses and what its settings are, as TOML. Text in single quotes is as it is. */
static const char manifest[] =
    "uses = ['nfc', 'mux.nfc']\n"
    "\n"
    "[about]\n"
    "en = ['Reader lights', 'Logs what the card reader shows, and answers the game with a version of its own.']\n"
    "zh = ['读卡器灯光', '在日志里记下读卡器的灯光，并可向游戏报告指定的读卡器版本。']\n"
    "ja = ['リーダーのライト', 'カードリーダーのライトをログに記録し、指定したバージョンをゲームに返します。']\n"
    "\n"
    "[about.show_light]\n"
    "default = true\n"
    "en = ['Log the light', 'Also logs the color of the light.']\n"
    "zh = ['记录灯光', '同时在日志里记下灯光的颜色。']\n"
    "ja = ['ライトを記録', 'ライトの色もログに記録します。']\n"
    "\n"
    "[about.fw_version]\n"
    "default = ''\n"
    "level = 'advanced'\n"
    "en = ['Reader version', 'The version of the reader that the game gets to see. Empty for that of sins.']\n"
    "zh = ['读卡器版本', '游戏看到的读卡器版本。留空则使用 sins 的。']\n"
    "ja = ['リーダーのバージョン', 'ゲームに見せるリーダーのバージョン。空欄なら sins のものを使います。']\n";

SINS_EXPORT HRESULT sins_plugin_register(const sins_api *api, sins_registrar *reg)
{
    return sins_register(api, reg, manifest, init, NULL);
}
