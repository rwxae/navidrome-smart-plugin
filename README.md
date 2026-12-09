# Navidrome Smart Plugin

Analyze listening activity of the user and build personalized mixes
with [AudioMuse AI](https://github.com/NeptuneHub/AudioMuse-AI).

## Requirements

- Navidrome
- AudioMuse AI

## Algorithm

### My Vibe

> TODO: Design a better solution. The current implementation is too simple and produces overly random results.

Takes the last 15 songs, estimates the average mood, and seeds Alchemy with it.

### Daily Mixes

1. Build a weighted listening profile

Fetch listening history from the last 6 months.

For each song, calculate a preference weight:

w = ln(1 + sum(e^(-decay_rate * age)))

Use a half-life of 45 days:

decay_rate = ln(2) / 45

2. Cluster the songs

Fetch the embedding for each song and build 6 clusters using the K-Means algorithm.

3. Find similar tracks

Filter out unwanted tracks from the clusters.

For each cluster:

1. Take N = min(top_songs, 17) songs (sorted by preference weight)
2. Run Alchemy on these songs to get similar tracks
3. Apply filters to similar tracks
4. Take 50 - N similar tracks and add them to the mix.
5. Save the playlist as Daily Mix #N

## Roadmap

- [ ] My Vibe
- [ ] Daily Mixes
- [ ] Your Artist Mixes

## Development

This project uses Nix as the primary build and development environment.
Enter the development shell with:

```sh
nix develop
```

If you don't use Nix, inspect `flake.nix` to find the required build tools.

Build the plugin with Cargo:

```sh
cargo build --target wasm32-wasip1
```

Navidrome expects an `.ndp` file containing `plugin.wasm` and `manifest.json`.
Use the `sandbox/build.sh` script (available as `build-plugin` for Nix users)
to generate one:

```sh
build-plugin
```

The plugin is saved to `sandbox/data/plugins/smart-plugin.ndp`.
You can copy it to your server, but I recommend using `sandbox/compose.yaml`
as a test environment instead.

First, create a backup of your server:

```sh
navidrome backup create [-d <folder>]
```

Copy the backup to `sandbox/data` so Docker can access it:

```sh
cp ~/Downloads/navidrome_backup_*.db sandbox/data
```

Restore the backup:

```sh
docker compose -f sandbox/compose.yaml run --rm navidrome \
  backup restore --backup-file /data/navidrome_backup_<date>.db
```

Start the dev server:

```sh
docker compose -f sandbox/compose.yaml up -d
```

Open [http://localhost:4533/app/#/plugin](Plugins) page and enable `smart-plugin`.

After making some changes, run `build-plugin` again to rebuild the plugin.
Open [http://localhost:4533/app/#/plugin](Plugins) page again, re-scan the plugins
and re-enable `smart-plugin`.

You can observe the logs with this command:

```sh
docker logs -f sandbox-navidrome-1 2>&1 | grep 'plugin=smart-plugin'
```
