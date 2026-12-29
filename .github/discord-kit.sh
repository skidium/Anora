#!/bin/sh
# Unpacks Discord's Social SDK for the iPhone app. Discord hands it out to developers only,
# so the copy here is locked. Without the password, download "Discord Social SDK for C++" from
# your own app on https://discord.com/developers and put its
# discord_partner_sdk.xcframework into ios/DiscordKit, or the app is built without Discord.
set -e
cd "$(dirname "$0")/.."
[ -d ios/DiscordKit/discord_partner_sdk.xcframework ] && exit 0
if [ -z "$DISCORD_KIT_PASSWORD" ]; then
    echo "::warning::Building without Discord: its kit is locked, see .github/discord-kit.sh"
    sed -i.bak '/discord_partner_sdk/d' ios/project.yml
    cd ios && exec xcodegen
fi
mkdir -p ios/DiscordKit
openssl enc -d -aes-256-cbc -pbkdf2 -iter 600000 -pass env:DISCORD_KIT_PASSWORD -in .github/discord-kit.enc | tar -xz -C ios/DiscordKit
