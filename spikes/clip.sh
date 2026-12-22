#!/usr/bin/env bash
# Throwaway: does an unfocused X11 client see new clipboard text? Prints hashes only.
last=""
while true; do
  if text=$(timeout 1 xclip -selection clipboard -o 2>/dev/null); then
    hash=$(printf %s "$text" | sha256sum | cut -c1-12)
    [[ $hash != "$last" ]] && echo "$(date +%T.%1N) changed $hash"
    last=$hash
  fi
  sleep 0.3
done
