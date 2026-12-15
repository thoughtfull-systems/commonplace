{ pkgs }:
let
  fonts = pkgs.makeFontsConf {
    fontDirectories = [
      pkgs.adwaita-fonts
      pkgs.dejavu_fonts
    ];
  };
in
pkgs.writeShellApplication {
  name = "commonplace-test-display";
  runtimeInputs = with pkgs; [
    coreutils
    dbus
    sway-unwrapped
    wtype
    jq
  ];
  text = ''
    runtime=$(mktemp -d /tmp/commonplace-sway.XXXXXX)
    export XDG_RUNTIME_DIR="$runtime" COMMONPLACE_HOME="$runtime/profile"
    export GDK_BACKEND=wayland GSK_RENDERER=cairo GSETTINGS_BACKEND=memory GTK_A11Y=none
    export FONTCONFIG_FILE=${fonts}
    export XDG_DATA_DIRS="${pkgs.gtk4}/share/gsettings-schemas/${pkgs.gtk4.name}''${XDG_DATA_DIRS:+:$XDG_DATA_DIRS}"
    unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET SWAYSOCK DBUS_SESSION_BUS_ADDRESS

    children=()
    trap '
      kill "''${children[@]}" 2>/dev/null || true
      wait || true
      rm -rf "$runtime"
    ' EXIT

    printf '%s\n' "xwayland disable" "output * mode --custom 1600x1000" >"$runtime/config"
    WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_HEADLESS_OUTPUTS=1 \
      sway --config "$runtime/config" > "$runtime/sway.log" 2>&1 &
    compositor=$!
    children+=("$compositor")
    export WAYLAND_DISPLAY=wayland-1 SWAYSOCK="$runtime/sway-ipc.$UID.$compositor.sock"
    for _ in {1..250}; do
      if [[ -S $runtime/$WAYLAND_DISPLAY && -S $SWAYSOCK ]]; then
        # A virtual keyboard gives test windows input focus, even without a real seat.
        wtype -s 3600000 &
        keyboard=$!
        children+=("$keyboard")
        for _ in {1..250}; do
          if swaymsg -t get_inputs -r | jq -e 'any(.[]; .type == "keyboard")' >/dev/null; then
            dbus-run-session -- "$@"
            exit 0
          fi
          kill -0 "$keyboard" 2>/dev/null || break
          sleep 0.02
        done
        break
      fi
      kill -0 "$compositor" 2>/dev/null || break
      sleep 0.02
    done
    cat "$runtime/sway.log" >&2
    exit 1
  '';
}
