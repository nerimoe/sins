/* sins plugin API, version 1. SPDX-License-Identifier: MIT, see LICENSE next to this file.

   A plugin is a 64-bit DLL in the `sins\plugins` folder next to sins.exe. It says its name and its
   version before it includes this header, and exports one function, which registers it with
   what it says of itself, as TOML:

       #define SINS_PLUGIN_NAME "example"
       #define SINS_PLUGIN_VERSION "1.0.0"
       #include "sins_plugin.h"

       static const char manifest[] =
           "uses = ['nfc']\n"
           "[about.port]\n"
           "default = 5\n"
           "en = ['Port', 'The COM port of the reader.']\n"
           "ja = ['...', '...']\n"; // Any number of languages, in UTF-8

       SINS_EXPORT HRESULT sins_plugin_register(const sins_api *api, sins_registrar *reg)
       {
           return sins_register(api, reg, manifest, my_init, NULL);
       }

   The manifest says which services the plugin uses and provides, and what its settings are.
   `init` can only use those. If `init` returns anything but S_OK, what it registered is undone.

   There are several ways to take part, here for the card reader:

       sins_state_subscribe, sins_state_set, ...  use what the service `nfc` offers
       sins_on_command, sins_on_reply       answer commands of the game along with others: `mux.nfc`
       sins_claim_commands                 answer all of them alone: `frame.nfc`
       sins_claim_device                   be the hardware: the device `nfc` of the service `raw.nfc`

   Built-in plugins and external DLLs start in topological order (`provides -> uses`).
   At runtime, external plugins always outrank built-in plugins; among external plugins, later
   files in `sins\plugins` (alphabetical) take precedence.

   Threads: the game waits for `init`, command handlers and raw devices, so keep them short.
   Subscribers run on a thread of the plugin's own. All functions may be called from any thread.

   Stopping: plugins may be stopped, and `init` may run again later. What a plugin has registered is
   undone for it, but it has to end its threads and free its memory in sins_on_stop. Until these have
   run, everything sins handed out can be used. Afterwards it is harmless, but does nothing.

   sins only loads plugins whose functions it has. This header exports the list of them along
   with your plugin, so there is nothing to do but to rebuild it when sins says that it uses a
   function that is not there.

   Names and payloads are listed in docs/plugins.md. */

#pragma once

#include <windows.h>

#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#define SINS_ABI_VERSION 1

/* State merge modes, for sins_add_state and in what sins_graph says of a state */
#define SINS_MERGE_HIGHEST 0
#define SINS_MERGE_OR      1
#define SINS_MERGE_MAX     2
#define SINS_MERGE_LATEST  3
#define SINS_MERGE_KEYED   4
/* An event: nothing is kept of what is set, so the state has no value and no sources */
#define SINS_MERGE_EVENT   5

/* Single-chain hook flow & outcome flags */
#define SINS_HOOK_CONTINUE 0
#define SINS_HOOK_STOP 1

#define SINS_HOOK_OUT_STOPPED 1
#define SINS_HOOK_OUT_MODIFIED 2

#define SINS_NOBODY UINT32_MAX /* No plugin has this ID */

/* Commands that every device has: the game has opened or closed it. There is nothing to answer. */
#define SINS_OP_OPEN  0xFFFFFF01u
#define SINS_OP_CLOSE 0xFFFFFF02u

/* Which kind of mirror answered, in a sins_mirror_event */
#define SINS_MIRROR_NONE             0
#define SINS_MIRROR_HID_READ         1
#define SINS_MIRROR_IOCTL            2
#define SINS_MIRROR_SERIAL_REQ_REPLY 3
#define SINS_MIRROR_SERIAL_STREAM    4
#define SINS_MIRROR_WRITE_BEHIND     5

/* What the hook of a device is run with, see sins_add_device: the first byte of the message. */
#define SINS_DEVICE_OPEN            11
#define SINS_DEVICE_CLOSE           12
#define SINS_DEVICE_WRITE           13
#define SINS_DEVICE_READ            14
#define SINS_DEVICE_IOCTL           15
#define SINS_DEVICE_WRITE_BEHIND    16
#define SINS_DEVICE_MIRROR_EVENT    17
#define SINS_DEVICE_MIRROR_OVERFLOW 18

/* First byte of a setting's value, and what kind of setting it is */
#define SINS_VALUE_ANY  0 /* Only for describing settings */
#define SINS_VALUE_BOOL 1 /* 1 byte */
#define SINS_VALUE_INT  2 /* 8 bytes, little endian */
#define SINS_VALUE_STR  3 /* UTF-8, not terminated */
#define SINS_VALUE_LIST 4 /* For each item: length (u32, little endian), value */

/* First byte of a card, matching SEGA eDetectCardType (see docs/plugins.md) */
#define SINS_CARD_MIFARE 0x10 /* uid_len[1], uid[uid_len], sector0[64] (blocks 0..=3) */
#define SINS_CARD_FELICA 0x20 /* IDm[8], optionally PMm[8] */

typedef struct sins_api sins_api;

/* What sins hands out. Only sins knows what is behind them. They stay valid for the life of the
   process, and may be used from any thread. */
typedef struct sins_ctx sins_ctx;
typedef struct sins_interface sins_interface;
typedef struct sins_exported sins_exported;
typedef struct sins_state sins_state;
typedef struct sins_subscription sins_subscription;
typedef struct sins_forward sins_forward;
typedef struct sins_hook sins_hook;
typedef struct sins_hook_ref sins_hook_ref;
/* What a plugin is registered with, in `sins_plugin_register` and in a `sins_loader_fn`, while
   that runs. */
typedef struct sins_registrar sins_registrar;

/* One command. Framing, escaping and checksums are already handled. */
typedef struct sins_command sins_command;
struct sins_command {
    uint32_t struct_size;
    uint32_t opcode;     /* Device opcode (e.g. 0x42 on nfc, 0x100 for io4 poll, or IOCTL code) */
    uint32_t unit;       /* LED board index; 0 for everything else */
    uint32_t addr;       /* Where on the line the board is: 0x08 for the LED board of the card reader, 0 for most */
    uint32_t status;     /* Protocol status byte (serial) or Win32 error code (IOCTL), preset 0 */
    uint32_t reply;      /* Whether to send a reply. Preset to what the hardware does */
    uint32_t handled;    /* Whether it has been answered, see sins_answer */
    uint32_t holder;     /* ID of the plugin that is asked first or SINS_NOBODY, see sins_hold */
    uint32_t default_status; /* What status and reply are unless somebody says otherwise */
    uint32_t default_reply;
    uint32_t keep;       /* See sins_keep */
    uint32_t prebuild;   /* Nonzero during speculative mirror prebuild, see sins_command_is_prebuild */
    const uint8_t *data; /* Request payload */
    size_t len;
    uint8_t *out;        /* Reply payload, see sins_reply */
    size_t out_cap;
    size_t out_len;
};

/* What the game process answered from a mirror by itself, see sins_raw_device. Only valid during
   the call. */
typedef struct sins_mirror_event {
    uint32_t kind;        /* SINS_MIRROR_* */
    uint32_t code;        /* IOCTL code or 0 */
    int32_t write_behind; /* Nonzero for a write that the game side sent on by itself */
    const char *slot_name;
    const uint8_t *req;
    size_t req_len;
    const uint8_t *reply;
    size_t reply_len;
} sins_mirror_event;

/* Raw access to a device, below its command parser, for sins_claim_device: the messages of the
   device's hook as calls. Unused callbacks may be NULL. */
typedef struct sins_raw_device {
    void *user_data;
    HRESULT (*on_open)(void *user_data);
    void (*on_close)(void *user_data);
    /* Bytes the game wrote (io4: one OUT report) */
    HRESULT (*on_write)(void *user_data, const uint8_t *data, size_t len);
    /* Bytes for the game (io4: one IN report). Must not block; set *out_len to 0 if there is
       nothing yet and it will be called again. */
    HRESULT (*on_read)(void *user_data, uint8_t *out, size_t out_cap, size_t *out_len);
    /* Return S_FALSE for the usual behavior. */
    HRESULT (*on_ioctl)(void *user_data, uint32_t code, const uint8_t *data, size_t len,
                        uint8_t *out, size_t out_cap, size_t *out_len);
    /* What the game process answered from a mirror by itself, or wrote behind, told afterwards
       and on the plugin's own thread, as state updates are. So is on_mirror_overflow. */
    void (*on_mirror_event)(void *user_data, const sins_mirror_event *event);
    void (*on_mirror_overflow)(void *user_data, uint64_t delta, uint64_t total);
    /* A write that the game side has answered already; on_write if NULL. */
    HRESULT (*on_write_behind)(void *user_data, const uint8_t *data, size_t len);
} sins_raw_device;

typedef void (*sins_write_bytes_fn)(void *user_data, const uint8_t *data, size_t len);
/* `data` is only valid during the call (`NULL` = absent, non-NULL with `len == 0` = empty). */
typedef void (*sins_value_fn)(void *user_data, const uint8_t *data, size_t len);
typedef void (*sins_source_fn)(
        void *user_data, uint32_t plugin_id, const char *plugin_name, uint64_t conn,
        const char *label, uint64_t rev, uint64_t changed_rev, const uint8_t *data, size_t len);
/* `conn` is the connection that set or released, as in `sins_source_fn` and in the connections
   of `sins_graph`: one plugin may hold several with the same label. */
typedef void (*sins_state_update_fn)(
        void *user_data, uint32_t source_id, const char *source_name, uint64_t conn,
        const char *label, const uint8_t *data, size_t data_len, const uint8_t *value,
        size_t value_len, int32_t changed);
typedef int32_t (*sins_command_fn)(void *user_data, sins_command *cmd);
typedef int32_t (*sins_hook_fn)(void *user_data, const uint8_t *input, size_t input_len, sins_write_bytes_fn write_out, void *write_data);

/* Cleans up. Returns a failure if parts of the plugin are still running. */
typedef HRESULT (*sins_stop_fn)(void *user_data);

typedef HRESULT (*sins_init_fn)(void *user_data, sins_ctx *ctx);

/* The settings have changed. S_OK if the plugin has applied them, S_FALSE to start it again. */
typedef HRESULT (*sins_update_fn)(void *user_data);
/* The topology has changed, see sins_on_topology. */
typedef void (*sins_topology_fn)(void *user_data, uint64_t seq);

/* Optional destructor called once when a subscription ends (`sins_state_unsubscribe` or plugin stop). */
typedef void (*sins_drop_fn)(void *user_data);

/* Return S_OK after registering a plugin with `reg` (sins_add_plugin), or S_FALSE if you don't
   know this file.
   `file` is a file in the plugins folder, as lines: its path, absolute and in UTF-8, and then
   what it exports, if it is a DLL. Only valid during the call. */
typedef HRESULT (*sins_loader_fn)(void *user_data, const char *file, sins_registrar *reg);

/* Use the functions below instead of this table. */
struct sins_api {
    void (*log)(void *handle, const char *message); /* Any handle */
    const char *(*plugin_name)(sins_ctx *);
    uint32_t (*plugin_id)(sins_ctx *);

    sins_exported *(*open_service)(sins_ctx *, const char *name);
    HRESULT (*close_service)(sins_exported *);
    sins_interface *(*resolve_service)(sins_ctx *, const char *name);
    int32_t (*has_member)(sins_interface *, const char *name);

    sins_state *(*add_state)(sins_exported *, const char *name, uint32_t merge_mode);
    sins_state *(*open_state)(sins_interface *, const char *name, const char *label);
    void (*state_close)(sins_state *);
    uint64_t (*state_set)(sins_state *, const uint8_t *data, size_t len);
    void (*state_release)(sins_state *);
    int32_t (*state_value)(sins_state *, sins_value_fn, void *user_data);
    void (*state_sources)(sins_state *, sins_source_fn, void *user_data);
    sins_subscription *(*state_subscribe)(
            sins_state *, sins_state_update_fn, void *user_data,
            sins_drop_fn drop_user_data);
    int32_t (*state_has_subscribers)(sins_state *);
    void (*state_unsubscribe)(sins_subscription *);
    HRESULT (*subscription_feeds)(sins_subscription *, sins_state *target);
    sins_forward *(*state_forward)(
            sins_state *, sins_state *target, const uint8_t *payload, size_t len);
    void (*state_unforward)(sins_forward *);

    HRESULT (*add_ref)(
            sins_exported *, const char *name, void *target_service, const char *target_member,
            const char *transform);
    HRESULT (*set_descriptor)(
            sins_exported *, const char *name, const uint8_t *descriptor, size_t descriptor_len);

    sins_hook *(*add_hook)(sins_exported *, const char *name, int32_t exclusive);
    sins_hook_ref *(*get_hook)(sins_interface *, const char *name);
    HRESULT (*hook_attach)(sins_hook_ref *, sins_hook_fn, void *user_data);
    HRESULT (*hook_attach_early)(sins_hook_ref *, sins_hook_fn, void *user_data);
    size_t (*hook_count)(sins_hook_ref *);
    uint64_t (*hook_rev)(sins_hook_ref *);
    int32_t (*hook_run)(
            sins_hook *, uint32_t first, const uint8_t *input, size_t input_len,
            uint32_t *out_provider, sins_write_bytes_fn write_out, void *write_data);
    uint32_t (*hook_detach_stuck)(sins_hook *, uint32_t min_age_ms);

    void (*hook_detach)(sins_hook_ref *);

    sins_hook *(*add_device)(sins_exported *, const char *id, const char *spec);
    HRESULT (*hook_mirror)(sins_hook_ref *, const char *name, const char *spec, sins_state *state);

    HRESULT (*add_plugin)(sins_registrar *, const char *manifest, sins_init_fn init, void *init_data);
    HRESULT (*add_loader)(sins_ctx *, sins_loader_fn, void *user_data);
    HRESULT (*on_stop)(void *handle, sins_stop_fn, void *user_data); /* Any handle */
    int32_t (*is_stopping)(void *handle);                     /* Any handle */
    HRESULT (*when)(
            sins_ctx *, const char *const *services, size_t count, sins_init_fn init, void *user_data);

    int32_t (*get_setting)(
            sins_ctx *, const char *key, sins_write_bytes_fn write_out, void *write_data);
    void (*setting_keys)(sins_ctx *, sins_write_bytes_fn write_out, void *write_data);
    HRESULT (*on_update)(sins_ctx *, sins_update_fn, void *user_data);
    int32_t (*wait_for_changes)(sins_ctx *, uint32_t timeout_ms);

    void (*graph)(sins_ctx *, const char *what, sins_write_bytes_fn write_out, void *write_data);
    HRESULT (*on_topology)(sins_ctx *, sins_topology_fn, void *user_data);

    HRESULT (*describe_settings)(sins_ctx *, const char *about);
    HRESULT (*unused_settings)(sins_ctx *, const char *const *aside, size_t aside_count,
                               const char *const *dropped, size_t dropped_count);
};

/* The functions of sins as this plugin has them: what `sins_plugin_register` is called with,
   which sins_register keeps here. */
__declspec(selectany) const sins_api *sins_plugin_api = NULL;

/* ---- Basics ---- */

static inline void sins_log(sins_ctx *ctx, const char *message)
{
    sins_plugin_api->log(ctx, message);
}

/* Unique ID of this plugin in startup order. */
static inline uint32_t sins_plugin_id(sins_ctx *ctx)
{
    return sins_plugin_api->plugin_id(ctx);
}

/* Runs `callback` when the plugin stops, once nothing calls into it any more. The last one added
   runs first. End your threads here, and wait for them. */
static inline HRESULT sins_on_stop(sins_ctx *ctx, sins_stop_fn callback, void *user_data)
{
    return sins_plugin_api->on_stop(ctx, callback, user_data);
}

/* Whether it is time for threads to end. */
static inline int sins_is_stopping(sins_ctx *ctx)
{
    return sins_plugin_api->is_stopping(ctx) != 0;
}

/* Runs `init` whenever all `services` are there, for services the plugin can do without. `init` gets
   a ctx of its own. What it registers through that is undone when one of the services goes away. */
static inline HRESULT sins_when(
        sins_ctx *ctx, const char *const *services, size_t count, sins_init_fn init, void *user_data)
{
    return sins_plugin_api->when(ctx, services, count, init, user_data);
}

/* This plugin's registered name. */
static inline const char *sins_plugin_name(sins_ctx *ctx)
{
    return sins_plugin_api->plugin_name(ctx);
}

/* ---- Use what another plugin offers ---- */

/* Whether the service has a state or hook of that name. */
static inline int sins_has_member(sins_interface *from, const char *name)
{
    return sins_plugin_api->has_member(from, name) != 0;
}

/* This plugin's own handle on a state: connected on first write and kept until the plugin stops
   (sins_state_close does nothing to it). NULL if missing. */
static inline sins_state *sins_get_state(sins_interface *from, const char *name)
{
    return sins_plugin_api->open_state(from, name, "");
}

/* Opens a separate labelled state connection (empty label returns sins_get_state's handle).
   Close it with sins_state_close when done. */
static inline sins_state *sins_open_state(
        sins_interface *from, const char *name, const char *label)
{
    return sins_plugin_api->open_state(from, name, label);
}

/* Closes a labelled state connection, removing its source and connection registration. */
static inline void sins_state_close(sins_state *state)
{
    sins_plugin_api->state_close(state);
}

/* Sets this connection's source, recomputes `value`, and queues subscriber updates asynchronously. */
static inline uint64_t sins_state_set(sins_state *state, const void *data, size_t len)
{
    return sins_plugin_api->state_set(state, (const uint8_t *) data, len);
}

/* Withdraws this connection's source while keeping the handle open. */
static inline void sins_state_release(sins_state *state)
{
    sins_plugin_api->state_release(state);
}

/* Invokes `callback` with the synchronously merged state value (`NULL` if absent). */
static inline int sins_state_value(sins_state *state, sins_value_fn callback, void *user_data)
{
    return sins_plugin_api->state_value(state, callback, user_data) != 0;
}

/* Calls back with every active source on `state`, highest priority first. */
static inline void sins_state_sources(sins_state *state, sins_source_fn callback, void *user_data)
{
    sins_plugin_api->state_sources(state, callback, user_data);
}

/* Subscribes to asynchronous updates on `state`: first what there is now, one update per source
   that has set something, then every set and release. An event (SINS_MERGE_EVENT) keeps nothing,
   so of one those are heard that happen from then on.
   `drop_user_data` (optional, may be NULL) is called once when the subscription ends
   (`sins_state_unsubscribe` or plugin stop), after no callback can still run. */
static inline sins_subscription *sins_state_subscribe(
        sins_state *state, sins_state_update_fn callback, void *user_data,
        sins_drop_fn drop_user_data)
{
    return sins_plugin_api->state_subscribe(
            state, callback, user_data, drop_user_data);
}

static inline int sins_state_has_subscribers(sins_state *state)
{
    return sins_plugin_api->state_has_subscribers(state) != 0;
}

/* Stops and frees a state subscription created by `sins_state_subscribe`. Safe to call from
   inside the callback itself (`drop_user_data` runs once the callback returns). */
static inline void sins_state_unsubscribe(sins_subscription *sub)
{
    if (sub) {
        sins_plugin_api->state_unsubscribe(sub);
    }
}

/* Declares that the callback of `sub` may set `target`, one of the plugin's own state handles.
   Answers that the game side mirrors from `target` then count as being rebuilt from the moment the
   subscription gets an update until the callback has returned, so the game waits a moment for them
   instead of reading the old ones. */
static inline HRESULT sins_subscription_feeds(sins_subscription *sub, sins_state *target)
{
    return sins_plugin_api->subscription_feeds(sub, target);
}

/* Every change of `state` (a set, or a source going away) writes `payload` to `target`, one of the
   plugin's own state handles, synchronously and by sins itself: like subscribing and setting
   `target` in the callback, without waiting for a thread. Meant for signals, such as asking a
   multiplexer to rebuild its answers. Ends with `sins_state_unforward` or when the plugin stops. */
static inline sins_forward *sins_state_forward(
        sins_state *state, sins_state *target, const uint8_t *payload, size_t len)
{
    return sins_plugin_api->state_forward(state, target, payload, len);
}

static inline void sins_state_unforward(sins_forward *forward)
{
    if (forward) {
        sins_plugin_api->state_unforward(forward);
    }
}

/* ---- Offer something to other plugins ---- */

/* Adds a state member with an explicit `SINS_MERGE_*` mode. */
static inline sins_state *sins_add_state(
        sins_exported *exported, const char *name, uint32_t merge_mode)
{
    return sins_plugin_api->add_state(exported, name, merge_mode);
}

/* Exports a reference onto `target_service.target_member`: a state whose storage and subscribers
   are those of the target. `transform` says how sins turns its values into those of the target, and
   back, in a line: NULL or "identity" for as they are; "bits <src_len> <dst_len> <src>:<dst> ..."
   to move single bits between masks of so many bytes; "int <offset>", with " invert" after it,
   for a signed 16-bit number turned into an unsigned one. */
static inline HRESULT sins_add_ref(
        sins_exported *exported,
        const char *name,
        void *target_service,
        const char *target_member,
        const char *transform)
{
    return sins_plugin_api->add_ref(exported, name, target_service, target_member, transform);
}

/* Says what a state, a reference or a hook of the service is, for whoever looks at the bus
   (sins_graph): bytes that mean something to those who know them, such as a control descriptor,
   and nothing to sins. */
static inline HRESULT sins_set_descriptor(
        sins_exported *exported, const char *name, const void *descriptor, size_t descriptor_len)
{
    return sins_plugin_api->set_descriptor(
            exported, name, (const uint8_t *) descriptor, descriptor_len);
}

/* Writes who has to do with whom on the bus, as lines of fields that tabs separate. `what` says
   which lines:

       "services"       name, ID of the provider, its name
       "members"        service, name, "state" or "hook", merge mode of a state (SINS_MERGE_*), then
                        for a reference the service and the member that it is of and its transform
                        as sins_add_ref takes it, then the descriptor in hex.
                        "members <service>" for those of one service
       "connections"    ID, ID of the plugin, its name, the service and the member through which it
                        is connected, its label
       "listeners"      ID of the plugin, its name, service, member: the subscribers of states and
                        the handlers of hooks

   In a field "\\", "\t" and "\n" stand for a backslash, a tab and a line break. Later versions
   may add fields at the end of a line. `write_out` is called once, with all of it. */
static inline void sins_graph(
        sins_ctx *ctx, const char *what, sins_write_bytes_fn write_out, void *write_data)
{
    sins_plugin_api->graph(ctx, what, write_out, write_data);
}

/* Describes settings that the plugin only knows of while it runs, such as one for each thing that
   it finds: `about` has them as the manifest has settings, in tables `[about.<key>]`. Users read
   of them in the config as of those of the manifest, with their defaults. They take the place of
   those described this way before, and are forgotten when the plugin stops. What is checked and
   what the plugin gets as its settings stay as the manifest says, so have "*" there to go with
   them and fill in their defaults yourself. */
static inline HRESULT sins_describe_settings(sins_ctx *ctx, const char *about)
{
    return sins_plugin_api->describe_settings(ctx, about);
}

/* Says which settings of the plugin's section, of those that are set, are nothing to it: with "*"
   in the manifest, sins takes every key there as one that the plugin uses, so the plugin sees to what
   they are itself. Those of `aside` are turned off in the config, where they stay until the plugin
   describes them by name (sins_describe_settings); those of `dropped` are removed from it. Both
   take the place of those said before, and are forgotten when the plugin stops. */
static inline HRESULT sins_unused_settings(sins_ctx *ctx, const char *const *aside, size_t aside_count,
                                          const char *const *dropped, size_t dropped_count)
{
    return sins_plugin_api->unused_settings(ctx, aside, aside_count, dropped, dropped_count);
}

/* Runs `callback` whenever what sins_graph gives has changed, with a sequence number that grows.
   Several changes at once may be told as one. */
static inline HRESULT sins_on_topology(sins_ctx *ctx, sins_topology_fn callback, void *user_data)
{
    return sins_plugin_api->on_topology(ctx, callback, user_data);
}

/* Teaches sins to load another kind of plugin, such as scripts. The callback is asked about every
   file in the plugins folder that neither sins nor a loader before it has made a plugin of, and
   again when a file changes. Call this in init. */
static inline HRESULT sins_add_loader(sins_ctx *ctx, sins_loader_fn callback, void *user_data)
{
    return sins_plugin_api->add_loader(ctx, callback, user_data);
}

/* ---- Be the hardware ---- */

/* A device of the cabinet is a hook that only one plugin can have, in the service `raw.<kind>` of
   its kind: `nfc` of `raw.nfc`, the light boards `led_1p` and `led_2p` of `raw.led15070`. The
   state `devices` of that service lists them, one per line as in `declare` of the service
   `devices`. NULL if the service has no such device. Have `raw.<kind>` in `uses` of the manifest,
   or wait for it with sins_when. */
static inline sins_hook_ref *sins_device(sins_interface *raw, const char *id)
{
    return sins_plugin_api->get_hook(raw, id);
}

/* Makes `id` a device of the service `svc`, which only whoever says what the cabinet has does:
   the built-in `devices` for what plugins declare in its state `declare`. `spec` says how the game
   reaches it, as TOML: `kind = "virtual"`; `kind = "serial"` with `port` and `baud`; `kind = "hid"`
   with `path`, `report_len` and `period_us`; `kind = "ioctl"` with `path`. sins runs the hook with
   each message of the game and gives the game what the handler writes back. The first byte of a
   message says what it is:

       SINS_DEVICE_OPEN                                      HRESULT (4 bytes LE)
       SINS_DEVICE_CLOSE                                     one byte, 0
       SINS_DEVICE_WRITE, SINS_DEVICE_WRITE_BEHIND, the bytes HRESULT
       SINS_DEVICE_READ, how many at most (u32 LE)           HRESULT, the bytes; must not block
       SINS_DEVICE_IOCTL, code, room for the answer          HRESULT, the output; S_FALSE for the
           (u32 LE each), the input                         usual handling
       SINS_DEVICE_MIRROR_EVENT, SINS_DEVICE_MIRROR_OVERFLOW  none, see sins_serve_device

   A handler that writes nothing back has nothing to say: the game gets S_OK and no bytes, and
   the usual handling for an IOCTL. sins_claim_device attaches a handler that turns the messages
   into the calls of a sins_raw_device. */
static inline sins_hook *sins_add_device(sins_exported *svc, const char *id, const char *spec)
{
    return sins_plugin_api->add_device(svc, id, spec);
}

/* ---- Commands ----

   The bytes of a device become commands in the service frame.<device>, and mux.<device> hands these to
   any number of plugins. A command travels as the address of a sins_command in the payload of a hook. */

/* Called with every command. Plugins are asked one after the other, external ones before built-in ones:

   SINS_HOOK_STOP      that is the answer, even if there is no more to it.
   SINS_HOOK_CONTINUE  after sins_answer, sins_reply and the like: that is the answer unless somebody
                      behind you has another one. Otherwise: not yours. */
typedef struct sins_command_handler {
    sins_command_fn callback;
    void *user_data;
} sins_command_handler;

static inline sins_command *sins_command_of(const uint8_t *input, size_t len)
{
    sins_command *cmd = NULL;

    if (len == sizeof(cmd)) {
        memcpy(&cmd, input, sizeof(cmd));
    }

    return cmd;
}

static inline int32_t sins_call_command_handler(
        void *user_data, const uint8_t *input, size_t len, sins_write_bytes_fn write, void *write_data)
{
    const sins_command_handler *handler = (const sins_command_handler *) user_data;
    sins_command *cmd = sins_command_of(input, len);
    uint32_t status, reply, handled, keep;
    size_t out_len;
    int32_t flow;

    (void) write;
    (void) write_data;

    if (cmd == NULL) {
        return SINS_HOOK_CONTINUE;
    }

    /* Somebody before us may have an answer, which stays unless we have one. */
    status = cmd->status;
    reply = cmd->reply;
    out_len = cmd->out_len;
    handled = cmd->handled;
    keep = cmd->keep;
    cmd->status = cmd->default_status;
    cmd->reply = cmd->default_reply;
    cmd->out_len = 0;
    cmd->handled = 0;
    cmd->keep = 0;
    flow = handler->callback(handler->user_data, cmd);

    if (flow == SINS_HOOK_STOP) {
        cmd->handled = 1;
    } else if (!cmd->handled) {
        cmd->status = status;
        cmd->reply = reply;
        cmd->out_len = out_len;
        cmd->handled = handled;
        cmd->keep = keep;
    }

    return flow;
}

static inline int32_t sins_call_reply_handler(
        void *user_data, const uint8_t *input, size_t len, sins_write_bytes_fn write, void *write_data)
{
    const sins_command_handler *handler = (const sins_command_handler *) user_data;
    sins_command *cmd = sins_command_of(input, len);

    (void) write;
    (void) write_data;

    return cmd != NULL ? handler->callback(handler->user_data, cmd) : SINS_HOOK_CONTINUE;
}

static inline HRESULT sins_free_command_handler(void *user_data)
{
    free(user_data);

    return S_OK;
}

static inline HRESULT sins_attach_command_handler(
        sins_interface *from, const char *name, sins_hook_fn call, sins_command_fn callback,
        void *user_data)
{
    sins_hook_ref *hook = sins_plugin_api->get_hook(from, name);
    sins_command_handler *handler;

    if (hook == NULL) {
        return E_INVALIDARG;
    }

    handler = (sins_command_handler *) malloc(sizeof(*handler));

    if (handler == NULL) {
        return E_OUTOFMEMORY;
    }

    handler->callback = callback;
    handler->user_data = user_data;
    sins_plugin_api->on_stop(from, sins_free_command_handler, handler);

    return sins_plugin_api->hook_attach(hook, call, handler);
}

/* Takes part in answering commands. `mux` is a service such as mux.nfc.
   Handlers run synchronously on the multiplexer's thread: keep them fast (slow ones are logged by
   name, and anything still running after 1.5 s is disabled until the plugin restarts). */
static inline HRESULT sins_on_command(sins_interface *mux, sins_command_fn callback, void *user_data)
{
    return sins_attach_command_handler(
            mux, "command", sins_call_command_handler, callback, user_data);
}

/* Changes replies once they are complete. The changes stay, whatever is returned.
   Runs synchronously like sins_on_command; keep it fast. */
static inline HRESULT sins_on_reply(sins_interface *mux, sins_command_fn callback, void *user_data)
{
    return sins_attach_command_handler(mux, "reply", sins_call_reply_handler, callback, user_data);
}

/* Answers all commands alone. `frame` is a service such as frame.nfc. Its multiplexer stops along with
   all plugins that depend on it. */
static inline HRESULT sins_claim_commands(
        sins_interface *frame, sins_command_fn callback, void *user_data)
{
    return sins_attach_command_handler(
            frame, "commands", sins_call_command_handler, callback, user_data);
}

/* From now on you are asked first, for this unit: when a command starts something that only you can go
   on with. Ends with sins_release, when somebody else does the same, and when the device is opened or
   closed. */
static inline void sins_hold(sins_ctx *ctx, sins_command *cmd)
{
    cmd->holder = sins_plugin_api->plugin_id(ctx);
}

static inline int sins_is_held(sins_ctx *ctx, const sins_command *cmd)
{
    return cmd->holder == sins_plugin_api->plugin_id(ctx);
}

static inline void sins_release(sins_ctx *ctx, sins_command *cmd)
{
    if (sins_is_held(ctx, cmd)) {
        cmd->holder = SINS_NOBODY;
    }
}

/* This answer is also what the game gets while nobody is there to give one, e.g. because you have stopped,
   until you give another one to the same command. Meant for what a device says that has nothing to do:
   games don't forgive it if a device is gone for a while. */
static inline void sins_keep(sins_command *cmd)
{
    cmd->keep = 1;
}

/* Nonzero during speculative mirror prebuild rather than a live game request. */
static inline int sins_command_is_prebuild(const sins_command *cmd)
{
    return cmd->prebuild != 0;
}

/* Answers the command, if there is nothing else to say. */
static inline void sins_answer(sins_command *cmd)
{
    cmd->handled = 1;
}

/* Sets the protocol status byte (serial) or Win32 error code (IOCTL). */
static inline void sins_set_status(sins_command *cmd, uint32_t status)
{
    cmd->handled = 1;
    cmd->status = status;
}

/* Controls whether a reply is sent at all. */
static inline void sins_set_reply(sins_command *cmd, int reply)
{
    cmd->handled = 1;
    cmd->reply = reply != 0;
}

/* Appends to the reply. What does not fit is cut off. */
static inline void sins_reply(sins_command *cmd, const void *data, size_t len)
{
    size_t room = cmd->out_cap - cmd->out_len;

    cmd->handled = 1;
    if (len > room) {
        len = room;
    }

    if (len > 0) {
        memcpy(cmd->out + cmd->out_len, data, len);
        cmd->out_len += len;
    }
}

/* ---- Registration & Global Services ---- */

/* Registers a plugin with `reg`: `manifest` says what it is, and `init` runs once all the
   services that it uses are there, and again if the plugin is started again after it was
   stopped. A DLL does this with sins_register, and a loader (sins_add_loader) with this, for the
   plugins that it makes of other files. The manifest is TOML. All of it may be left out:

       min_sins = "0.6.3"          # the first version of sins that it runs with
       provides = ["example"]     # services that it opens with sins_open_service
       uses = ["nfc"]             # services that it resolves with sins_resolve_service
       resident = true            # it cannot be stopped before sins ends, as it cannot start
                                  # over; it cannot use services except in sins_when

       [category]                 # what it is for, in a word: lists of plugins show those of a
       order = 300                # category together, the categories by their order. Those of sins:
       en = "Lights"              # 100 Input, 200 Card readers, 300 Lights, 400 Network,
       zh = "灯光"                # 500 Cabinet, 600 Game, 700 sins

       [about]                    # what the plugin is called and what it does, by language
       en = ["Example", "What it does."]

       [about.port]               # a setting `port` in the plugin's section of sins.toml. The user
       default = 5                # is told about any others there
       min = 1                    # for numbers
       max = 16
       level = "advanced"         # written with a warning not to change it without knowing why;
                                  # "hidden" for one that is not written to the config
       secret = true              # a token, a password or the like: nobody is told what it is
       en = ["Port", "The COM port of the reader."]

       [about.token]              # a setting without a default says what it is: "bool", "int",
       type = "string"            # "string", "list", or "any"

   A key may have dots, for a section in the plugin's own, such as "keyboard.test", whose table
   `[about.keyboard]` has the texts of that section; "*" stands for any key, and "urls.*" for any
   of the section "urls": sins gives those to the plugin as they are, which sees to what they are
   itself. Say in the texts what the user has, wants and gets to see, rather than how it works.
   Text in single quotes is as it is, so there is nothing to escape in C; in double quotes, `\n`
   is a line break, for a description of several lines. sins says in its log what it does not know
   of a manifest and leaves it out: a plugin that needs sins to know it says so with `min_sins`.

   The name of the plugin, its version and the URL of its update manifest (see "Updates" in
   docs/plugins.md) are SINS_PLUGIN_NAME, SINS_PLUGIN_VERSION and SINS_PLUGIN_UPDATE_URL, defined
   before this header is included, and not in the manifest. A loader says them in the manifest of
   what it registers, as `name`, `version` and `update_url`. */
static inline HRESULT sins_add_plugin(
        sins_registrar *reg, const char *manifest, sins_init_fn init, void *init_data)
{
    return sins_plugin_api->add_plugin(reg, manifest, init, init_data);
}

/* Registers the plugin of this DLL, in `sins_plugin_register`, with what that is called with:
   `api` are the functions of sins that the DLL lists, which every function of this header calls
   from then on. The rest is as for sins_add_plugin. */
static inline HRESULT sins_register(
        const sins_api *api, sins_registrar *reg, const char *manifest, sins_init_fn init,
        void *init_data)
{
    if (api == NULL || reg == NULL) {
        return E_FAIL;
    }

    sins_plugin_api = api;
    return sins_add_plugin(reg, manifest, init, init_data);
}

/* Opens a service that the plugin has in `provides` of its manifest. One declared with a
   name that ends in "*" after a "." or a "/", such as "raw.*", stands for any service of that
   beginning: the plugin opens those that it has while it runs, at any time.

   The members of a service are known as <name>.<member>, with the name of the service up to a "/"
   in it: `p1_button1` of "mai2/io" is mai2.p1_button1, and `devices` of "raw.nfc" is
   raw.nfc.devices. So "/" is for services that have their members under one name, each of them
   there on its own. Among those a name is one member: a second one of it is not added, and the
   log says so. */
static inline sins_exported *sins_open_service(sins_ctx *ctx, const char *name)
{
    return sins_plugin_api->open_service(ctx, name);
}

/* Takes back a service that was opened under a name declared with a "*" at its end, while the
   plugin goes on. Whoever uses it stops, as when the plugin that provides a service stops. */
static inline HRESULT sins_close_service(sins_exported *exported)
{
    return sins_plugin_api->close_service(exported);
}

static inline sins_interface *sins_resolve_service(sins_ctx *ctx, const char *name)
{
    return sins_plugin_api->resolve_service(ctx, name);
}

static inline sins_hook *sins_add_hook(sins_exported *exported, const char *name)
{
    return sins_plugin_api->add_hook(exported, name, 0);
}

/* Same, but it belongs to the first handler alone. A plugin that only has others in front of it stops
   until it gets its turn. */
static inline sins_hook *sins_add_exclusive_hook(sins_exported *exported, const char *name)
{
    return sins_plugin_api->add_hook(exported, name, 1);
}

/* Consumer view of an owned hook, for attaching handlers or checking whether any are attached. */
static inline sins_hook_ref *sins_hook_ref_of(sins_hook *hook)
{
    return (sins_hook_ref *) hook;
}

static inline sins_hook_ref *sins_get_hook(sins_interface *from, const char *name)
{
    return sins_plugin_api->get_hook(from, name);
}

static inline HRESULT sins_hook_attach(sins_hook_ref *hook, sins_hook_fn callback, void *user_data)
{
    return sins_plugin_api->hook_attach(hook, callback, user_data);
}

/* Same, but the callback comes before all that are attached with sins_hook_attach, whichever plugins
   they are of: for what the others are to find done already. */
static inline HRESULT sins_hook_attach_early(
        sins_hook_ref *hook, sins_hook_fn callback, void *user_data)
{
    return sins_plugin_api->hook_attach_early(hook, callback, user_data);
}

static inline int sins_hook_is_empty(sins_hook_ref *hook)
{
    return sins_plugin_api->hook_count(hook) == 0;
}

static inline size_t sins_hook_count(sins_hook_ref *hook)
{
    return sins_plugin_api->hook_count(hook);
}

/* Runs all handlers on `input`. Returns SINS_HOOK_OUT_* flags. If there are any, `write_out` is
   called with the result before this returns. `provider` gets the ID of the plugin that returned
   SINS_HOOK_STOP, and may be NULL. */
static inline int32_t sins_hook_run(
        sins_hook *hook, const void *input, size_t len, uint32_t *provider,
        sins_write_bytes_fn write_out, void *write_data)
{
    return sins_plugin_api->hook_run(
            hook, SINS_NOBODY, (const uint8_t *) input, len, provider, write_out, write_data);
}

/* Same as sins_hook_run, but the handlers of the plugin with the ID `first` come before all others. */
static inline int32_t sins_hook_run_from(
        sins_hook *hook, uint32_t first, const void *input, size_t len, uint32_t *provider,
        sins_write_bytes_fn write_out, void *write_data)
{
    return sins_plugin_api->hook_run(
            hook, first, (const uint8_t *) input, len, provider, write_out, write_data);
}

/* If a handler on `hook` has been running for at least `min_age_ms`, detaches and quarantines its
   plugin and returns its ID (`SINS_NOBODY` if none). */
static inline uint32_t sins_hook_detach_stuck(sins_hook *hook, uint32_t min_age_ms)
{
    return sins_plugin_api->hook_detach_stuck(hook, min_age_ms);
}

/* If plugins are starting or stopping right now, waits until that is done and returns nonzero. For those
   that offer a service and find nobody to turn to. */
static inline int sins_wait_for_changes(sins_ctx *ctx, uint32_t timeout_ms)
{
    return sins_plugin_api->wait_for_changes(ctx, timeout_ms) != 0;
}

/* Name of the plugin that provides a service. Returns its length, or 0 if there is none. */
/* The name of the plugin that has the service, written to `out` with a zero at its end as far as
   it fits in `cap` bytes. Returns how long the name is, 0 if nobody has the service. */
typedef struct sins_provider_ {
    const char *service;
    char *out;
    size_t cap;
    size_t len;
} sins_provider_;

static inline void sins_provider_find_(void *user_data, const uint8_t *data, size_t len)
{
    sins_provider_ *want = (sins_provider_ *) user_data;
    const char *text = (const char *) data;
    size_t name_len = strlen(want->service);
    size_t at = 0;

    /* A line is the service, the ID of its provider, and the name of that. */
    while (at < len) {
        size_t end = at;
        size_t tabs = 0;
        size_t from = 0;

        while (end < len && text[end] != '\n') {
            if (text[end] == '\t' && ++tabs == 2) {
                from = end + 1;
            }
            end++;
        }
        if (from != 0 && at + name_len < len && text[at + name_len] == '\t'
                && memcmp(text + at, want->service, name_len) == 0) {
            want->len = end - from;
            if (want->out != NULL && want->cap > 0) {
                size_t n = want->len < want->cap - 1 ? want->len : want->cap - 1;

                memcpy(want->out, text + from, n);
                want->out[n] = '\0';
            }
            return;
        }
        at = end + 1;
    }
}

static inline size_t sins_service_provider(
        sins_ctx *ctx, const char *service, char *out, size_t cap)
{
    sins_provider_ want;

    want.service = service;
    want.out = out;
    want.cap = cap;
    want.len = 0;
    sins_graph(ctx, "services", sins_provider_find_, &want);

    return want.len;
}

/* ---- Settings ---- */

/* Keys are relative to the plugin's section, e.g. "keyboard.test". If a setting is not set or not
   usable, these return the default it was described with, or else `fallback`. */

typedef struct sins_value_ {
    uint8_t *data;
    size_t cap;
    size_t len;
} sins_value_;

static inline void sins_value_store_(void *user_data, const uint8_t *data, size_t len)
{
    sins_value_ *value = (sins_value_ *) user_data;

    value->len = len;
    memcpy(value->data, data, len < value->cap ? len : value->cap);
}

/* Length of the encoded value, or 0. Only `cap` bytes of it are stored. */
static inline size_t sins_get_setting_(sins_ctx *ctx, const char *key, uint8_t *data, size_t cap)
{
    sins_value_ value = { data, cap, 0 };

    return sins_plugin_api->get_setting(ctx, key, sins_value_store_, &value) != 0 ? value.len : 0;
}

static inline int sins_setting_bool(sins_ctx *ctx, const char *key, int fallback)
{
    uint8_t data[2];

    if (sins_get_setting_(ctx, key, data, sizeof(data)) != 2 || data[0] != SINS_VALUE_BOOL) {
        return fallback;
    }

    return data[1] != 0;
}

static inline int64_t sins_setting_int(sins_ctx *ctx, const char *key, int64_t fallback)
{
    uint8_t data[9];
    int64_t value;

    if (sins_get_setting_(ctx, key, data, sizeof(data)) != 9 || data[0] != SINS_VALUE_INT) {
        return fallback;
    }

    memcpy(&value, data + 1, sizeof(value));

    return value;
}

/* Stores a terminated string. `cap` must be at least 1; what does not fit is cut off. */
static inline void sins_setting_string(
        sins_ctx *ctx, const char *key, const char *fallback, char *out, size_t cap)
{
    /* The terminator takes the place of the first byte. */
    size_t len = sins_get_setting_(ctx, key, (uint8_t *) out, cap);

    if (len > 0 && out[0] == SINS_VALUE_STR) {
        len = (len < cap ? len : cap) - 1;
        memmove(out, out + 1, len);
    } else {
        len = strlen(fallback);
        len = len < cap ? len : cap - 1;
        memcpy(out, fallback, len);
    }

    out[len] = '\0';
}

/* Runs `callback` when the plugin's settings have changed. Without it, the plugin starts again. */
static inline HRESULT sins_on_update(sins_ctx *ctx, sins_update_fn callback, void *user_data)
{
    return sins_plugin_api->on_update(ctx, callback, user_data);
}

static inline uint32_t sins_le32(const uint8_t *p)
{
    return (uint32_t)p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 | (uint32_t)p[3] << 24;
}

static inline uint64_t sins_le64(const uint8_t *p)
{
    return (uint64_t)sins_le32(p) | (uint64_t)sins_le32(p + 4) << 32;
}

/* A handler for the hook of a device that turns its messages into the calls of the
   sins_raw_device that `user_data` points to, see sins_add_device. */
static inline int32_t sins_serve_device(
        void *user_data, const uint8_t *in, size_t len, sins_write_bytes_fn write_out,
        void *write_data)
{
    const sins_raw_device *raw = (const sins_raw_device *)user_data;
    void *ud = raw->user_data;
    uint8_t head[4];
    HRESULT hr = S_OK;

    if (len == 0) {
        return SINS_HOOK_STOP;
    }
    switch (in[0]) {
    case SINS_DEVICE_OPEN:
        hr = raw->on_open ? raw->on_open(ud) : S_OK;
        break;
    case SINS_DEVICE_CLOSE:
        if (raw->on_close) {
            raw->on_close(ud);
        }
        head[0] = 0;
        write_out(write_data, head, 1);
        return SINS_HOOK_STOP;
    case SINS_DEVICE_WRITE:
        hr = raw->on_write ? raw->on_write(ud, in + 1, len - 1) : S_OK;
        break;
    case SINS_DEVICE_WRITE_BEHIND:
        if (raw->on_write_behind) {
            hr = raw->on_write_behind(ud, in + 1, len - 1);
        } else {
            hr = raw->on_write ? raw->on_write(ud, in + 1, len - 1) : S_OK;
        }
        break;
    case SINS_DEVICE_READ:
    case SINS_DEVICE_IOCTL: {
        /* The HRESULT, then the bytes */
        int ioctl = in[0] == SINS_DEVICE_IOCTL;
        size_t at = ioctl ? 5 : 1;
        uint8_t fixed[4 + 512];
        uint8_t *out = fixed;
        size_t cap, n = 0;

        if (len < at + 4) {
            return SINS_HOOK_STOP;
        }
        cap = sins_le32(in + at);
        if (cap > sizeof(fixed) - 4) {
            out = (uint8_t *)malloc(4 + cap);
            if (!out) {
                return SINS_HOOK_STOP;
            }
        }
        if (ioctl) {
            hr = raw->on_ioctl
                    ? raw->on_ioctl(ud, sins_le32(in + 1), in + 9, len - 9, out + 4, cap, &n)
                    : S_FALSE;
        } else {
            hr = raw->on_read ? raw->on_read(ud, out + 4, cap, &n) : S_OK;
        }
        if (hr < 0 || (ioctl && hr == S_FALSE)) {
            n = 0;
        } else {
            hr = S_OK;
        }
        memcpy(out, &hr, 4);
        write_out(write_data, out, 4 + (n < cap ? n : cap));
        if (out != fixed) {
            free(out);
        }
        return SINS_HOOK_STOP;
    }
    case SINS_DEVICE_MIRROR_EVENT: {
        /* Kind, write behind and slot (a byte each), the code, then the name of the mirror, the
           request and its answer, each after its length (a byte, and u16 LE for the others). */
        sins_mirror_event event;
        char name[256];
        const uint8_t *p = in + 1;
        const uint8_t *end = in + len;
        size_t name_len;

        if (!raw->on_mirror_event || len < 9 || (size_t)(end - (p + 8)) < p[7]) {
            return SINS_HOOK_STOP;
        }
        event.kind = p[0];
        event.write_behind = p[1];
        event.code = sins_le32(p + 3);
        name_len = p[7];
        memcpy(name, p + 8, name_len);
        name[name_len] = 0;
        event.slot_name = name;
        p += 8 + name_len;
        if (end - p < 2 || (size_t)(end - (p + 2)) < (size_t)(p[0] | p[1] << 8)) {
            return SINS_HOOK_STOP;
        }
        event.req_len = (size_t)(p[0] | p[1] << 8);
        event.req = p + 2;
        p += 2 + event.req_len;
        if (end - p < 2 || (size_t)(end - (p + 2)) < (size_t)(p[0] | p[1] << 8)) {
            return SINS_HOOK_STOP;
        }
        event.reply_len = (size_t)(p[0] | p[1] << 8);
        event.reply = p + 2;
        raw->on_mirror_event(ud, &event);
        return SINS_HOOK_STOP;
    }
    case SINS_DEVICE_MIRROR_OVERFLOW:
        if (raw->on_mirror_overflow && len >= 17) {
            raw->on_mirror_overflow(ud, sins_le64(in + 1), sins_le64(in + 9));
        }
        return SINS_HOOK_STOP;
    default:
        hr = E_FAIL;
        break;
    }
    memcpy(head, &hr, 4);
    write_out(write_data, head, 4);
    return SINS_HOOK_STOP;
}

/* Replaces a device, command parser included: `device` is from sins_device, and `raw` has to stay
   as it is until the plugin stops. Of several plugins, the one loaded last gets the device. Games
   don't forgive a device that does not answer within 2 seconds, so do this once you can. */
static inline HRESULT sins_claim_device(sins_hook_ref *device, const sins_raw_device *raw)
{
    return sins_plugin_api->hook_attach(device, sins_serve_device, (void *)raw);
}

/* Takes the handlers of the plugin off a hook again, while the plugin goes on. */
static inline void sins_hook_detach(sins_hook_ref *hook)
{
    sins_plugin_api->hook_detach(hook);
}

/* Gives a device back to whoever else wants it, such as the built-in emulation. */
static inline void sins_release_device(sins_hook_ref *device)
{
    sins_hook_detach(device);
}

/* Mirrors (`state != NULL`) or clears (`state == NULL`) a response state on a device: the game
   side answers requests that match `spec` from it by itself, while the plugin is the one that
   has the device. `spec` is TOML:

       kind = "serial_req_reply"   # hid_read, ioctl, serial_req_reply, serial_stream, write_behind
       code = 0                    # of an IOCTL, or the period of a stream in microseconds
       exact_len = 0               # how long a request is, 0 for any
       key = [0x30]                # what a request starts with after its frame
       mask = [0xff]               # which bits of `key` count, all without it
       patches = [1, 2, 1]         # bytes copied from the request into the answer: from, to, how many

       [framing]                   # how requests and answers are wrapped, raw without it
       mode = "delimited"
       sync = 0xe0
       escape = "add"              # none, add, sub, xor
       esc = 0xd0
       esc_arg = 1
       include_sync = true
       len_offset = 0
       len_bias = 0
       min_body_len = 0
       checksum = "sum"            # none, sum, neg_sum, xor
       checksum_start = 0 */
static inline HRESULT sins_device_mirror(
        sins_hook_ref *device, const char *name, const char *spec, sins_state *state)
{
    return sins_plugin_api->hook_mirror(device, name, spec, state);
}

/* ---- Entry points ---- */

#ifdef __cplusplus
#define SINS_EXPORT extern "C" __declspec(dllexport)
#else
#define SINS_EXPORT __declspec(dllexport)
#endif

/* What the DLL says of itself to sins, which reads it from the file before it loads the DLL: what
   it is, and which functions of sins it uses. The functions are the entries of `sins_api`, which a
   plugin has as a table in the order of this header; it lists each by its name and by a number
   that says what the function is, with all that it takes and gives. sins looks each one up by
   name, loads the DLL only if it has them all as the plugin takes them, and gives it the table
   in the order of the list as it registers: so sins may get functions, and have them in any
   order, without plugins being built again. The list is made from what sins declares, and a test of sins keeps it so: do
   not change it.

   Define SINS_PLUGIN_NAME, and SINS_PLUGIN_VERSION and SINS_PLUGIN_UPDATE_URL if the plugin has
   them, before including this header in one file of the plugin: that is where it says its name,
   which sins also reads of a DLL that it does not load, to update it. */
/* <functions> */
#define SINS_FUNCTIONS(X) \
    X(log, 0xddbabd53eebed10aULL) \
    X(plugin_name, 0xf22b3f7fa669d5e8ULL) \
    X(plugin_id, 0x9e484d5976d6d0f0ULL) \
    X(open_service, 0x5644fcf72e7885b8ULL) \
    X(close_service, 0x2524542e8701d3d1ULL) \
    X(resolve_service, 0xce6e88db2bc316e6ULL) \
    X(has_member, 0xd03855c4c3ce1d01ULL) \
    X(add_state, 0xf6d596aaa0c1c154ULL) \
    X(open_state, 0xc276639266aba4ddULL) \
    X(state_close, 0xbb542dc1e798f296ULL) \
    X(state_set, 0x4bce4cc4bcfa6dc9ULL) \
    X(state_release, 0xdc4de30b12d92311ULL) \
    X(state_value, 0x37769ee24e94e526ULL) \
    X(state_sources, 0x322c38a544864681ULL) \
    X(state_subscribe, 0x3b4a361ad8d47570ULL) \
    X(state_has_subscribers, 0x712dac1bf8fe409bULL) \
    X(state_unsubscribe, 0x04949c6948da9edaULL) \
    X(subscription_feeds, 0xf4c1b3edf3b38bcfULL) \
    X(state_forward, 0xda8fbc8f52f07a56ULL) \
    X(state_unforward, 0x5a70359e9acdce7eULL) \
    X(add_ref, 0x80f699b0ebceaaacULL) \
    X(set_descriptor, 0x8457c3b6e1b1f106ULL) \
    X(add_hook, 0x2b934468549ebdecULL) \
    X(get_hook, 0xbbc7fe1a7f0ae5bcULL) \
    X(hook_attach, 0x513c23ab67495f7bULL) \
    X(hook_attach_early, 0xd7582f51bf7b76efULL) \
    X(hook_count, 0x18d28678203a5738ULL) \
    X(hook_rev, 0x0a5a11062d65590fULL) \
    X(hook_run, 0x16206743a5a11dc0ULL) \
    X(hook_detach_stuck, 0x1b7117828687ca9eULL) \
    X(hook_detach, 0x8bf1f3e716f95b85ULL) \
    X(add_device, 0x055d0a0f6e1e9f09ULL) \
    X(hook_mirror, 0xd89f932cc918380bULL) \
    X(add_plugin, 0x0a79fc921da73aedULL) \
    X(add_loader, 0xc6a5822ba8a36898ULL) \
    X(on_stop, 0x6fab0b7ec0040ea0ULL) \
    X(is_stopping, 0xfd8c7b4c5fad70cbULL) \
    X(when, 0xae6f22daedcfb8f5ULL) \
    X(get_setting, 0xdc2e65bd251837c1ULL) \
    X(setting_keys, 0xb164542500f8798dULL) \
    X(on_update, 0x18083df8ec3c522aULL) \
    X(wait_for_changes, 0x64903ba581d50960ULL) \
    X(graph, 0x969213aed56599f0ULL) \
    X(on_topology, 0xcb683da03f39a91aULL) \
    X(describe_settings, 0x5569771faef361ceULL) \
    X(unused_settings, 0xf71d24ca7bfeeb2fULL) \

/* </functions> */

typedef struct sins_function {
    char name[40];
    uint64_t signature;
} sins_function;

typedef struct sins_dll_interface {
    char magic[8];
    uint32_t struct_size;
    uint32_t functions;
    uint32_t unused[8];
    char name[64];
    char version[32];
    char update_url[256];
} sins_dll_interface;

#ifdef SINS_PLUGIN_NAME
#ifndef SINS_PLUGIN_VERSION
#define SINS_PLUGIN_VERSION ""
#endif
#ifndef SINS_PLUGIN_UPDATE_URL
#define SINS_PLUGIN_UPDATE_URL ""
#endif

#define SINS_FUNCTION_(name, signature) { #name, signature },
SINS_EXPORT extern const sins_function sins_plugin_functions[];
__declspec(selectany) const sins_function sins_plugin_functions[] = { SINS_FUNCTIONS(SINS_FUNCTION_) };

SINS_EXPORT extern const sins_dll_interface sins_plugin_interface;
__declspec(selectany) const sins_dll_interface sins_plugin_interface = {
    {'s', 'i', 'n', 's', 'p', 'l', 'u', 'g'},
    sizeof(sins_dll_interface),
    sizeof(sins_plugin_functions) / sizeof(sins_plugin_functions[0]),
    {0},
    SINS_PLUGIN_NAME,
    SINS_PLUGIN_VERSION,
    SINS_PLUGIN_UPDATE_URL,
};
#endif

/* Export `sins_plugin_register(const sins_api *api, sins_registrar *reg)` from your DLL using
   `SINS_EXPORT`. `api` stays where it is for as long as sins runs, `reg` is for the call. */
typedef HRESULT (*sins_register_fn)(const sins_api *api, sins_registrar *reg);
