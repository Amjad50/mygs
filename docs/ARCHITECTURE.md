# MyGS architecture

How MyGS is put together. See also [what it does](FEATURES.md),
[product principles](PRODUCT_SPEC.md) and [engineering standards](ENGINEERING.md).

## 1. Shape

Every Linux desktop runs the full desktop app (`mygs`, on iced) and its own host (`myhost`).
The machine that runs a game is its host for that session. Android phone and TV
are receiver apps built from shared Kotlin and native code. The Android JNI crate
is in the root Rust workspace, with the bridge and the `mygs-sign-in` helper. The desktop
app keeps its own workspace.

```text
Local app and tray ---- control.sock ---- mygs-host.service
                                             |
                                  store services and jobs
                                  game guardian and adapters
                                             |
                                          api.sock
                                             |
                                    capture-station
                                             |
                               QUIC control, UDP or QUIC media
                                             |
                             Linux, phone and TV receivers
```

| Part | Location | Role |
| --- | --- | --- |
| Coordinator | `host/` (`myhost`) | User service that owns library, admission, jobs and host state. Starts and stops workers. |
| Guardian | `host/src/bin/myguardian.rs` | One per game; owns the game's process group and guarantees teardown. |
| Capture worker | `host/src/bin/capture-station.rs`, `mss/` | Capture, encode and media transport for a session. |
| Store sources | `stores/steam`, `stores/epic`, `stores/gog`, `stores/amazon` | Store-specific discovery, accounts, downloads, launch recipes and cloud. Steam includes a TypeScript helper (`helper/`, steam-user) and a C# managed Valve core (`runtime/`); Epic drives the pinned Legendary, GOG gogdl and Amazon nile. |
| Platform crates | `platform/`: `mygs-downloads`, `mygs-runners`, `mygs-extension`, `mygs-recomp`, `mygs-discovery`; `input/`: `myinput` | Shared mechanisms: download scheduling, compatibility tools and environments, the extension protocol, recompiled games, input, discovery. |
| Library model | `core/` (`mygs-library`) | Shared game model, local games, extension sources, content leases, the settings registry, the log helper. |
| Desktop app | `apps/desktop-native` (iced UI), `bridge/` (`mygs-bridge`), `apps/sign-in` (`mygs-sign-in` store sign-in helper) | The full app on every laptop and PC, with its own host: presentation, navigation and interactive sign-in screens. |
| Tray | Desktop app binary | Hosting on/off and Exit MyGS. Can run without the main window. |
| Android apps | `apps/android` | `:phone` and `:tv` build separate APKs from shared `:core`, `:ui-common` and `:receiver` modules. Phone adds virtual controllers and controller-only join. |
| Receiver | `host/src/bin/myclient.rs`, `myinputv-guard.rs` | Native playback from a paired host or through the local Continue here path. |

## 2. State ownership

Host data has one authoritative owner. Devices keep their own preferences and
credentials for reaching their peers.

| State | Owner |
| --- | --- |
| Library, install state, artwork, favorites and hidden games | Host. The clients keep views and caches. |
| Store accounts and connections | Host store services. Store secrets use the Secret Service. |
| Download queue, jobs, history and notifications | Host. Workers execute jobs and clients display their records. |
| Launch reservation, game process and attached screen | Host daemon admits play and tracks ownership. The capture worker holds the stream session. The guardian supervises the game. |
| Launch, progress and Cloud | Host resolves the route and progress location. Cloud records and pending uploads are scoped by game and account. |
| Compatibility tools and environments | Host through `mygs-runners`. |
| Standard game settings | Host registry and stored values. Source declarations supply supported settings, choices and defaults. |
| A game's own stream and overlay values | Host where the game is, per game and per device (`game_on_device` scope, `<profile>/clients/<device>/game-values/<game>.json`). They shadow the device's general setting. |
| Device-local settings | The playing device keeps its stream preferences and display overrides. Desktop window preferences and phone virtual controller layouts are local. |
| Per-device stream settings | Host. Overrides are keyed by the device id and apply when that device streams. The device's own preferences apply where no override is set. |
| The group, device key and reach hints | Host, per device. `group.json` holds the signed entries and this device's id (members, names and removals are derived, nothing else is stored); the identity key is the host certificate, given to the bridge over the control socket and to `myclient` over stdin only. `reach-hints.json` is a cache of addresses keyed by device id, never a device list. `leave-outbox-<entry>.json` keeps one leave until a member acknowledges it, and `ended.json` keeps the removals of a group that ended here, so a removed device still gets its signed removal (30 days at most, both). Android keeps its own copy of the same files through the native crate. |

## 3. Processes and lifecycle

- `mygs-host.service` runs independently of the window. The desktop starts the
  service when needed. The tray is part of the desktop binary.
- Closing the window leaves MyGS running. Hosting off stops streaming and
  discovery. Exit MyGS stops the host and its workers as well as the app.
- The host owns pause-while-playing. The desktop app stays open during play
. The game and stream can outlive the desktop window or app process.
- The desktop app asks its hosts for changes from one 5 second heartbeat
  (`apps/desktop-native/src/app/rest.rs`). While the Library is open and nothing goes on, the
  app hears only of new answers, so an idle window draws nothing. Of a large library the app
  builds only the tiles near the window.
- While a stream is active the host defers scheduled background work such as
  sync and artwork (`host.quiet_while_streaming`, on by default).
- Early checks on the launch path are local, free of side effects and never wait. Getting a
  game ready ahead of Play (store sign-in, a first-launch baseline) is separate background
  work through the store contract's `get_ready`; it runs one at a time and gives way to a
  launch.
- The host cleans its own storage (stale partial downloads, unused compatibility tools,
  old extension versions, snapshots, update files). A pass runs at most once a day, only
  after 30 minutes of uptime and 10 quiet minutes, and stops when activity returns
  (`host_daemon/storage_sweep.rs`, `storage_rules.rs`). There is no setting.

## 4. Interfaces

| Interface | Between | Trust |
| --- | --- | --- |
| Local Unix sockets | Desktop bridge, tray, local helpers and coordinator | `$XDG_RUNTIME_DIR/mygs-host/control.sock` accepts owner operations. `api.sock` serves library, launch and runtime routes and backs paired requests forwarded by the worker. |
| Native QUIC API (Quinn, Rustls TLS 1.3) | Paired devices and host worker | Per-device credentials pinned to the host certificate. `FeatureRequest::validate` checks the route and permission. Group members can manage My devices. Ungrouped clients retain legacy console-access rules. Paired game actions use `POST /mygs/v1/games/<id>/actions/<item>`. `/mygs/v1/library` carries a body-hash ETag and answers `304` to a matching `If-None-Match`, as `/mygs/v1/art` does. Art kinds are `cover`, `background`, `logo`, `icon` and, scaled for small screens, `thumb` (300x450), `backdrop` (1280x720) and `mark` (640x360); an older host answers `400` for the scaled kinds over QUIC and the TV and phone then use the full kinds. The TV and phone send their feature calls to one host over one cached connection, closed while their library is paused; a request is never resent once written. A restarted host keeps its stateless reset key, so a client's old connection is reset at once. |
| UDP media | Host worker and capable receivers | Plain UDP for video and game audio, admitted by a token from the QUIC session. Encrypted when it leaves the home network. QUIC is the fallback. Test connection shares this handshake. |
| Finding a host | Every client and its paired hosts | `mss_transport::reach::find` tries the saved address, the host's reported addresses, its Tailscale names, the rotating LAN find name and, after a miss, what other paired hosts last saw (`GET /mygs/v1/reach/<fingerprint>`). Every answer must prove the pinned certificate. |
| Members coming and going | Host worker | While in a group the worker listens for `_mygs._udp` (`Station::keep_watching`). A member's name that appears, or a member a sync brought in, leads to a pinned contact, which marks it online on both sides and syncs. A name that goes away, a failed contact and no contact from the member meanwhile make it offline. The addresses in an announcement are never used here. Each sync between members also carries where the sender listens and where it knows the other members (`reach` in `group.hello` and in the ok verdict); an address learned this way is kept in `reach-hints.json` and tried at once, and only first-hand addresses are passed on. A contact that fails is tried again after about 5 and 30 seconds, unless the member's name went away. |
| Desktop updates | The desktop app | The bridge reads the public release list, takes only the file for this install from the project's GitHub releases, and checks address, SHA-256 and version (`bridge/src/update.rs`, `update/install.rs`). `packaging/install-update` runs as root through `pkexec` and checks sum, package name and version again on a copy only root can write. `update/finish.sh` quits MyGS, puts an unpacked tar in place and starts it again. |
| Android updates and Wake | Paired hosts and clients | A paired host serves the current phone and TV APKs to its Android receivers over the paired QUIC route. The Android apps also read the public release list (`ReleaseList.kt`) and take an APK only from the project's GitHub releases, checked by address, SHA-256, package, signer and version. Clients can send Wake-on-LAN to a paired desktop that is not answering. |
| Extension adapter protocols 2 and 3 | Coordinator and extension adapters (emulator, launcher, store) | [Extension standard](extensions/STANDARD.md) |
| Paired jobs | Paired devices and the coordinator | `GET /mygs/v1/jobs`, `POST /mygs/v1/games/<id>/jobs/<item>`, `POST /mygs/v1/jobs/<uuid>/cancel`. `POST /mygs/v1/jobs/install` and `POST /mygs/v1/jobs/uninstall` reply `{id}` only (an uninstall of a copy that is not installed or whose game runs is refused with 409 and its code). `POST /mygs/v1/jobs/resume` resumes a paused job and retries an ended one, where the job's kind allows it to a paired device (`remote_jobs::paired_may`); each paired row says so in `may: {resume, pause}`. The host checks remote permission and software changes on start and strips worker plans, and the changes a recomp install asks the owner about, from paired job records. Only the owner's local app can accept those. |
| Questions | Host to its own app and to paired devices | `ask.list`, `ask.get`, `ask.answer` and `ask.launch` on the control socket; `GET /mygs/v1/asks`, `GET /mygs/v1/asks/<id>`, `POST /mygs/v1/asks/<id>/answer` and `POST /mygs/v1/asks/launch` for paired devices. The question uses the page vocabulary, and `present` says how it shows. An answer names the revision it saw, so of two answers one wins. An extension asks through `ask.describe` and `ask.answer`. |
| Extension job worker | Coordinator and a guarded extension worker | `MYGS_JOB_PROGRESS_FD` carries progress and terminal frames. `MYGS_JOB_ID` identifies the host job. The host stores generated executable digests in the extension's `.generated.json` and verifies them at launch. |
| Store worker protocols | Coordinator and Steam helper, Valve core, Legendary | Private child processes over stdin/stdout; credentials never on the command line |
| Launch progress | Coordinator to the client that pressed Play | Named steps (Checking, Starting Steam, Signing in, Installing requirements, Syncing saves, Starting game, Playing) and one note (`slow`, `repeat`); never reports a game as accepted early. Streamed launches carry them in `launch-preparation-v2` frames, and v1 receivers keep the two phases. |
| Pages | Host to desktop, phone and TV | `mygs-page` defines the shared vocabulary. The host serves game and extension pages, resolved values and revisions. Clients render supported items and send writes and actions back to the host. |
| Live settings | Host, running adapter and overlay or receiver | The host applies supported live writes to the active session. |

Discovery is an untrusted hint. Pairing trust is independent of store accounts.
My devices membership builds on existing pair credentials and introductions.
Every route of the host is under `/mygs/v1/`.

Settings pages: the control socket serves `settings.page.list`, `settings.page.get` and `settings.page.set` (this device's own host, owner), and paired devices use `GET` and `PUT /mygs/v1/settings/pages[/<page>]`, permission-checked in `feature.rs`. The host builds each page from the registry (`core/src/settings_page.rs`), settles reach per item, locks host items for a paired viewer and re-checks every write against the served revision, reach and choices (`bridge/API.md`).

## 5. Where each concern belongs

| Concern | Belongs in | Notes |
| --- | --- | --- |
| Authentication with stores | Store source, run by the coordinator | Interactive screens in the client; the result goes to the host |
| Downloads | Shared scheduler (`mygs-downloads`) and store download code, run by the download worker | One queue, one job record, store-specific transfer |
| Game locations and games folders | Coordinator: `locations.json` (`storage_control`), resolved by `game_folders.rs` | Sources only name their games folder (Steam `Steam`, Epic `Epic Games`, manifest `games_folder`); every install path asks the resolver |
| Launch route choice | Store source policy, called by the coordinator before preparation | Automatic uses checked route facts. |
| Launch execution | Coordinator, guardian, runners | One game per host; guaranteed teardown |
| Pad kinds each game accepts | Host: `controller_support.rs` (Learned `controller_support.json` in the host data directory, Shipped `host/data/controller_support.json`); the stream worker's `pad_check.rs` sees an ignored pad, the daemon's `pad_notice.rs` offers another kind | Automatic order and sources |
| Saves and progress location | Coordinator, using a shared progress-location record | Store sources only map their cloud namespaces onto it |
| Cloud sync | Store source (Steam core, Legendary) at launch and exit | Persisted last-sync record in the coordinator |
| Compatibility tools | `mygs-runners` | Proton families are rows of `platform/runners/families.toml`, no family in code; GE-Proton is the Automatic family; Steam installs follow Steam's choice |
| Open questions and their answers | Host, in `asks/asks.json`. What a question is about keeps its own owner, such as the uninstall journal, which decides whether the question is still open. Clients display and answer. | One owner per question |
| Notifications | Coordinator decides the kind; clients and the tray present | Events and things that need the player; none during play |
| Logging | Shared log helper in every process; one timeline file | Rules in [engineering standards](ENGINEERING.md) |
| Presentation, navigation, focus | Clients | Rules in [design.md](design.md) |

## 6. Store contract

Shared orchestration lives in the coordinator; store sources supply capabilities. A store source implements one contract:

- **Account:** state (connected, expired, offline, signed out), sign-in steps the client must show, sign-out.
- **Library:** owned and installed games with stable ids, artwork and update availability.
- **Install:** plan an install (size, locations), run it as a job on the shared queue, verify, repair, move, uninstall.
- **Launch:** route facts (what can run this game now, known blockers), a launch recipe, and readiness checks that are local only. `get_ready` makes the account session ready, or one game's next launch, ahead of time; its default does nothing, and `prepares` says whether it would do something for a game. `Readiness.pending` names what a store would still prepare for a game.
- **Cloud:** capability (none, store cloud), sync at launch and after exit, conflict facts for the shared prompt.
- **Pages:** store and game descriptions from `extras`. The host routes store-owned
  actions and values through `extra_action`.
- **Errors:** typed categories and stable codes from `mygs_store_contract::codes`.

Signed out, a store starts nothing: `account`, `library` and `get_ready` read local state only and start no helper, core or tool, and sign-out stops what sign-in started. The host has one gate, `store_ops::may_run`, from `Store::account`: the account loop's session check and sync, and `store.sync`, run only for a store that is not signed out. A store that is signed in but still waits for its component is offline and syncs nothing; the component's arrival starts that sync. `testing::signed_out_starts_nothing` checks a store with its own process probe. Extension stores are outside the gate: the adapter must run to answer `hello` and `account.get`.

Unsupported capabilities are declared, not faked; the UI hides what a store does not offer. Real differences stay visible in the contract (for example Steam's two launch routes, Epic's Legendary-only transfer), rather than being forced into one shape.

The `Store` trait,
typed errors and contract suite live in `stores/contract/`. The host registers
the built-in stores `SteamStore`, `EpicStore`, `GogStore` and `AmazonStore` in
`host/src/host_daemon/store_registry.rs`.
GOG and Amazon keep their games' library source as their id (`gog`, `amazon`), so the ids of
the extension era stay. `host_daemon/store_content.rs` owns `stores.json` and the support downloads; all four
built-in stores are always added. There are no Ubisoft, EA or Rockstar stores: their games come through Steam or Epic, and host start
drops them from an older `stores.json`.
Their ids and `steam` and `epic` are reserved (`store_registry::RESERVED_IDS`): an extension
with one is refused at install (`store-id-reserved`) and never attached, and its removal
never detaches the built-in store. The bridge uses neutral operations, including `store.*`, `jobs.*` and page actions.
Steam-specific launch and owner operations keep their `steam.*` names.

### Store components

The programs a store needs beyond MyGS itself are its components. `stores/components.json` lists the exact version,
address, checksum and size of each; the list is built into the host and installed as `share/components.json`. A store
can have several: the first in the list is what its sign-in needs, the others are needed to play.

- **In the AppImage:** all of them. Its start script (`packaging/AppRun`) puts them in the folder below, so nothing is downloaded.
- **On disk:** `<data>/mygs/store-content/<store>/<name>-<version>/`. The folder gets this name only when the download
  is complete, checked and unpacked, so a folder that is there is ready. Versions live side by side.
- **Lookup** (`mygs_store_contract::content`): the program a `MYGS_*_BINARY` variable names, if that file exists; the
  component; then the places beside the MyGS program. Stores look at each start of the program, so a component that
  arrives while the host runs is used without a restart.
- **Download:** each component is one `tool_install` job beside the download slots, and a second request joins it. After
  a break or a host restart it goes on from the bytes on disk; while the network is away the queue tries again, at most
  15 s apart for someone who waits. The whole file is checked at the end. A missing or refused file, a second wrong checksum and a
  full disk, which is checked before the first byte, end the job. `setup.step` and `stores.available` give `done_bytes`,
  `total_bytes`, `progress` and a `step` of `waiting`, `downloading`, `retrying` (with `retry_at`), `paused` or `unpacking`, counted
  over the components that are waited for. A `setup.step` that ends on a full disk names `bytes_needed` in its `choice`.
- **Who waits:** a store refuses only the sign-in step that needs its first component, with `store-support-required`; the
  same step can be sent again once it is there. The Steam notice is shown from the host's copy until the helper is there,
  and the yes goes to the helper, which alone writes `consent.json`, before the first attempt. A job that brings or checks
  game files waits for the first component before its worker starts, also after a restart, and a plan that needs it waits
  up to 20 s, 8 s for a paired device, whose own limit is 20 s. An installed Epic game needs Legendary to start, and a
  Steam game that starts without the Steam app needs the core: Play has a set-up step for it, and a start from another
  device waits up to 12 s and is then refused with `store-support-required` (`host_daemon/store_parts.rs`).
- **When:** a store without an account downloads nothing by itself. The press on a store starts its sign-in and this
  download together, at
  once, also while a game runs; tools that MyGS fetches by itself, such as Proton, wait until it is there. Signing in
  or out never stops it. In the background, and only while no game runs or streams, the host fetches the sign-in
  component of a store with an account (Epic's also for its installed games, which can play offline), and any other component that was here before or whose store already has its own files for playing here
  (`HostPolicy::plays_here`). An accepted game download fetches all components of its store. Where Steam's are all there
  and Valve's files are not, the host queues their set-up itself, unless the owner cancelled it and only while no game runs. After an update is installed, the host that still runs fetches what
  the new list changes (`stores.update-components`); the update never waits for it.
- **Old versions** of a component go at host start, once this version is there and none of the old programs runs.

The trait defines launch recipes, preparation and Cloud. Steam and Epic still use paths of their own for
Play and for Cloud around play, behind the host interfaces.

Built-in stores launch through the contract.
A registered store that declares `Launch`, is not Steam or Epic and lists its games through
`Store::library` (not a legacy catalogue) is played through `host_library/store_launch.rs`:
the early check reads `route_facts` and `readiness` (the preferred available route); the
launch then takes `recipe`, runs its `prepare` steps in order (stopped when the launch is
dropped or after `PREPARATION_DEADLINE`, then refused as `cancelled`) and turns the recipe into the
same `Game` an extension plan gives (a recipe asking for a compatibility tool gets the tool
and environment MyGS picks by its normal rules). A blocked route or a failed check is refused
with its code. Secret arguments reach only the game's argv; the log names the route and
counts. A store without `Launch` keeps `STORE_LAUNCH_UNAVAILABLE`. Steam and Epic keep their
own launch paths.

### Adding a store

A new store adds a `stores/<store>/` crate implementing the contract, plus its own transfer and sign-in code. It must not add top-level settings, screens, bridge commands or job formats; if it needs a capability the contract lacks, the contract is extended for every store.

## 7. Transport, capture and playback

Streamscope, the MyGS gamescope build, is the only capture method
. Every game, including an
extension's, runs inside it. Frames stay on the GPU on NVIDIA, Intel and AMD hosts (on Intel
and AMD when the VA import probe passes). They
go through system memory only when the GPU path has certainly failed on that host: no NVENC
and the probe fails, no GPU encoder opens, or a frame import fails. The Vulkan layer and
OpenGL library (64-bit and 32-bit) stay only to report the game's size for Follow the game. The stream
follows the size the game renders, through the bundled Gamescope's output mode patch
(`dependencies/gamescope-pts`); Follow the game is a per-game Resolution value
. Game audio is isolated without changing the system default device.
The Linux receiver uses SDL for playback. Android uses MediaCodec.

QUIC carries pairing, the stream offer, control, input, keyframe requests and
delivery reports. Capable peers negotiate video and game audio over a
token-checked plain UDP socket, which is fixed in code with no setting
. QUIC carries media until UDP attaches and
remains the fallback. The host keeps earlier peers on
QUIC. The late packet window follows Latency: 40 ms for Lowest latency, 80 ms for
Balanced, 120 ms for Smoothest. Forward error correction
defaults to Adaptive: the host varies video parity for compatible receivers. On
is fixed 4+1 and Off sends none. The host paces video by rate, answers
negotiated keyframe requests and caps the encoder buffer at about one frame
where the encoder supports it. It uses receiver delivery reports to move
automatic bitrate both ways. A paired receiver can run a UDP connection test,
and the host keeps stream settings per paired Linux device. Game mode is always on. Recovery and frame cap support depend on the receiver and encoder.
A standalone host without the bundled compositor still sends the legacy stream
format, which the Linux client plays through ffplay.

The [streaming guide](streaming/README.md) owns operating requirements and
measurement methods. Keep capture, encoding, transport, decoding, presentation
and physical output timing distinct.

### Ownership across asynchronous operations

| Lifetime | Owner and check |
| --- | --- |
| Running game | `RunningGame.instance_id` survives a screen change. Attached controllers use this lifetime. |
| Playing screen | `codec_change::Screen` checks the game, connection and `RunningGame.session_id` before changing media or reporting failure. |
| Live output | `game_follow/output.rs` holds the live change slot through retirement, output acknowledgement, replacement and publication. `ModeUpdate` restores the snapshot on failed delivery for the same attachment. |
| Capture attempt | `runtime_live.rs` reserves the next epoch in the attachment spec. Acceptance advances the media epoch. |
| Controller setup | `controller_seats.rs` owns reservation identity. `runtime_slots_build.rs` returns the device result for completion under the host lock. |
| Launcher interaction | MyNav's `Ui` owns shared held keys. A queued action names its window and control identities. |
| Receiver launch | The desktop game page identifies status polls by attempt. The Android watchdog retires each stream's hold at disconnect. |

See the [streaming guide](streaming/README.md).

## 8. Ownership rules

- A host owns at most one game. Launch, resume, close and disconnect grace belong
  to the coordinator. For an eligible take-over the daemon transfers the game
  reservation before the worker closes the old screen. The game stays on the
  original host.
- A source that hands off to an existing store process needs explicit containment and cleanup proof; compositor startup alone is insufficient.
- Input belongs to the receiving window or session; focus loss releases held input.
- Linux-specific capture, audio, input and lifecycle stay behind platform boundaries. Linux is the maintained host platform.

## 9. Licensing

New MyGS code is MIT. Study behaviour and public interfaces; do not copy or translate GPL implementation into MIT components. External runtimes and Valve core dependencies keep their own notices and are not relicensed through process separation. See [LICENSES.md](../LICENSES.md).
