# A machine a person sits at: the prompt, the pager, the file manager and the terminal's look.
# On a Mac also the settings of the terminal app and of Herdr (neither app is installed here)
# and the monospace fonts.
{
  lib,
  pkgs,
  isDarwin,
  ...
}:
let
  # A bare ls outside the home folder is lsd -l; at home, or with arguments, it is plain lsd.
  shellInit = ''
    ls() {
      if [ "$PWD" = "$HOME" ]; then lsd "$@"; elif [ $# -eq 0 ]; then lsd -l; else lsd "$@"; fi
    }
  '';
  # Files yazi shows with bat, and offers to open in an editor.
  textFiles = lib.splitString " " "txt md json yaml yml toml xml html css js ts py rb go rs sh zsh bash fish lua vim nix c h cpp hpp java swift kt sql env conf cfg ini log";
  # The file manager's colours: each entry is a style and the globs it applies to, in the order
  # yazi tries them.
  rule =
    style: globs:
    map (url: style // { inherit url; }) (
      lib.filter (g: g != "") (lib.splitString " " (lib.replaceStrings [ "\n" ] [ " " ] globs))
    );
in
{
  home.packages =
    (with pkgs; [
      lsd
      ov
      ffmpegthumbnailer
      p7zip
      poppler
      imagemagick
      yubikey-manager
      ookla-speedtest
    ])
    ++ lib.optionals isDarwin (
      with pkgs;
      [
        nerd-fonts.jetbrains-mono
        nerd-fonts.commit-mono
        nerd-fonts.monaspace
        nerd-fonts.fira-code
        nerd-fonts.geist-mono
        nerd-fonts.iosevka
        nerd-fonts.symbols-only
        nerd-fonts.victor-mono
        cascadia-code
        source-code-pro
        maple-mono.NF
      ]
    );

  home.shellAliases.cat = "bat";
  home.sessionVariables.BAT_PAGER = "ov";
  programs.delta.options = {
    syntax-theme = "base16";
    pager = "ov";
  };
  programs.bash.initExtra = shellInit;
  programs.zsh.initContent = shellInit;
  programs.carapace.enable = true;

  programs.starship = {
    enable = true;
    settings = {
      format = "$username$hostname$directory$git_branch$git_status$git_state$line_break$character";
      right_format = "$status$python$nodejs$golang$rust";
      username.show_always = true;
      username.format = "[$user]($style)@";
      hostname.ssh_only = false;
      hostname.format = "[$hostname]($style): ";
      status.disabled = false;
      package.disabled = true;
      cmd_duration.disabled = true;
      directory.fish_style_pwd_dir_length = 1;
      directory.truncation_length = 1;
      directory.truncate_to_repo = false;
      command_timeout = 1000;
      nodejs.format = "[$symbol($version )]($style)";
      python.format = "[$symbol($version )]($style)";
      golang.format = "[$symbol($version )]($style)";
      rust.format = "[$symbol($version )]($style)";
    };
  };

  programs.tmux = {
    prefix = "C-a";
    mouse = true;
    terminal = "tmux-256color";
    historyLimit = 50000;
    baseIndex = 1;
    escapeTime = 0;
    keyMode = "vi";
    plugins = [ pkgs.tmuxPlugins.yank ];
    extraConfig = ''
      # Extended keys (CSI u), and the outer terminals that have them and true colour.
      set -s extended-keys on
      set -s extended-keys-format csi-u
      set -as terminal-features ",xterm-ghostty:RGB:extkeys"
      # The clipboard through OSC 52, focus events for editors.
      set -s set-clipboard on
      set -g focus-events on
      # The title the program set, else the command and the folder.
      set -g set-titles on
      set -g set-titles-string "#{?#{==:#{pane_title},#{host}},#{pane_current_command} · #{b:pane_current_path},#{pane_title}}"
      set -ga update-environment "GPG_TTY"
      set -g pane-base-index 1
      set -g renumber-windows on

      # Option-key bindings, no prefix.
      bind -n M-'-' split-window -v -c "#{pane_current_path}"
      bind -n M-'\' split-window -h -c "#{pane_current_path}"
      bind -n M-c new-window -c "#{pane_current_path}"
      bind -n M-o select-pane -t :.+
      bind -n M-l next-layout
      bind -n M-n next-window
      bind -n M-p previous-window
      bind -n M-x confirm-before -p "kill-pane #P? (y/n)" kill-pane

      set -g status-style "bg=default,fg=white"
      set -g status-left "#[bold]#S "
      set -g status-left-length 20
      set -g status-right ""
      set -g window-status-format "#I:#W"
      set -g window-status-current-format "#[bold]#I:#W"
    '';
  };

  programs.lazygit = {
    enable = true;
    settings = {
      notARepository = "skip";
      gui = {
        scrollHeight = 5;
        showFileTree = true;
        showCommandLog = true;
        nerdFontsVersion = "3";
        theme = {
          activeBorderColor = [
            "green"
            "bold"
          ];
          inactiveBorderColor = [ "default" ];
          selectedLineBgColor = [ "#3d3d3d" ];
        };
      };
      git = {
        diffRenderers = [
          {
            colorArg = "always";
            command = "delta --paging=never";
          }
        ];
        autoFetch = true;
        autoRefresh = true;
        mainBranches = [
          "main"
          "master"
        ];
      };
      os.editPreset = "vscode";
    };
  };

  xdg.configFile."lsd/config.yaml".text = builtins.toJSON {
    blocks = [
      "name"
      "size"
      "date"
      "user"
      "permission"
    ];
    color.when = "always";
    date = "relative";
    sorting = {
      column = "extension";
      dir-grouping = "first";
    };
    no-symlink = true;
    total-size = true;
  };

  # ov's keys follow lazygit's: , and . page, < and > go to the ends. The defaults those keys and
  # g, G, j, [ and ] held move to other keys, since ov picks at random between two actions on one key.
  xdg.configFile."ov/config.yaml".text = builtins.toJSON {
    General.WrapMode = true;
    KeyBind = {
      exit = [
        "Escape"
        "q"
      ];
      cancel = [ "ctrl+c" ];
      down = [
        "Enter"
        "Down"
        "j"
      ];
      up = [
        "Up"
        "k"
      ];
      page_up = [
        "PageUp"
        ","
        "ctrl+b"
      ];
      page_down = [
        "PageDown"
        "."
        "ctrl+v"
      ];
      page_half_up = [ "ctrl+u" ];
      page_half_down = [ "ctrl+d" ];
      top = [
        "Home"
        "<"
        "g"
      ];
      bottom = [
        "End"
        ">"
        "G"
      ];
      search = [ "/" ];
      backsearch = [ "?" ];
      next_search = [ "n" ];
      next_backsearch = [ "N" ];
      help = [ "ctrl+h" ];
      next_mark = [ "]" ];
      previous_mark = [ "[" ];
      multi_color = [ "alt+." ];
      delimiter = [ "alt+," ];
      mark_number = [ "'" ];
      goto = [ ":" ];
      line_number_mode = [ "#" ];
      jump_target = [ "J" ];
      next_doc = [ "}" ];
      previous_doc = [ "{" ];
    };
  };

  programs.yazi = {
    enable = true;
    shellWrapperName = "y";
    settings = {
      mgr = {
        show_hidden = false;
        ratio = [
          2
          2
          4
        ];
        sort_by = "extension";
        sort_dir_first = true;
        linemode = "size";
      };
      opener = {
        view = [
          {
            run = "bat %s";
            block = true;
            desc = "View with bat";
          }
        ];
        edit = [
          {
            run = "code %s";
            desc = "Edit with VS Code";
          }
        ];
      };
      open.prepend_rules =
        map (ext: {
          url = "*.${ext}";
          use = [
            "view"
            "edit"
          ];
        }) textFiles
        ++ [
          {
            mime = "text/*";
            use = [
              "view"
              "edit"
            ];
          }
        ];
    };
    # Enter opens nothing; e chooses the opener.
    keymap.mgr.prepend_keymap = [
      {
        on = ",";
        run = "arrow -90%";
        desc = "Page up";
      }
      {
        on = ".";
        run = "arrow 90%";
        desc = "Page down";
      }
      {
        on = "<";
        run = "arrow -999";
        desc = "Go to top";
      }
      {
        on = ">";
        run = "arrow 999";
        desc = "Go to bottom";
      }
      {
        on = "<A-.>";
        run = "hidden toggle";
        desc = "Toggle hidden files";
      }
      {
        on = "e";
        run = "open --interactive";
        desc = "Edit (choose opener)";
      }
      {
        on = "<Enter>";
        run = "noop";
        desc = "Disabled";
      }
    ];
    theme.filetype.rules = lib.concatLists [
      (rule {
        is = "block";
        fg = "#5f87d7";
      } "*")
      (rule {
        is = "char";
        fg = "#87d75f";
        bold = true;
      } "*")
      (rule { fg = "#008787"; } "*/")
      (rule {
        is = "exec";
        fg = "#ff8700";
        bold = true;
      } "*")
      (rule {
        is = "fifo";
        fg = "#af0087";
      } "*")
      (rule {
        is = "orphan";
        fg = "#080808";
        bg = "#ff0000";
        bold = true;
      } "*")
      (rule {
        is = "sock";
        fg = "#ff005f";
      } "*")
      (rule {
        is = "sticky";
        fg = "#5fffd7";
        bg = "#1c1c1c";
      } "*")
      (rule {
        fg = "#ff005f";
        bg = "#87005f";
        bold = true;
        underline = true;
      } "*LS_COLORS")
      (rule { fg = "#dadada"; } "*.txt")
      (rule
        {
          fg = "#ffd700";
          bold = true;
        }
        ''
          *README *README.rst *README.md *LICENSE *LICENSE.md *COPYING *INSTALL *COPYRIGHT *AUTHORS
          *HISTORY *CONTRIBUTORS *CONTRIBUTING *CONTRIBUTING.md *CHANGELOG *CHANGELOG.md *CODEOWNERS
          *PATENTS *VERSION *NOTICE *CHANGES
        ''
      )
      (rule { fg = "#d7ff00"; } "*.log")
      (rule { fg = "#d7d700"; } ''
        *.adoc *.asciidoc *.etx *.info *.markdown *.md *.mkd *.mdx *.nfo *.org *.norg *.pod *.rst
        *.tex *.textile
      '')
      (rule { fg = "#d7af00"; } "*.bib *.json *.jsonc *.json5 *.hjson *.jsonl *.jsonnet")
      (rule { fg = "#afaf00"; } "*.libsonnet")
      (rule { fg = "#d7af00"; } ''
        *.ndjson *.msg *.pgn *.rss *.xml *.fxml *.toml *.yaml *.yml *.RData *.rdata *.xsd *.dtd
        *.sgml *.rng *.rnc
      '')
      (rule { fg = "#5f5f87"; } ''
        *.accdb *.accde *.accdr *.accdt *.db *.fmp12 *.fp7 *.localstorage *.mdb *.mde *.sqlite
        *.typelib *.nc
      '')
      (rule { fg = "#af87ff"; } "*.cbr *.cbz *.chm *.djvu *.pdf *.PDF *.mobi *.epub")
      (rule {
        fg = "#87afff";
        underline = true;
      } "*.docm")
      (rule { fg = "#87afff"; } "*.doc *.docx *.odb *.odt *.rtf *.pages")
      (rule { fg = "#d75f00"; } "*.odp *.pps *.ppt *.pptx *.ppts")
      (rule {
        fg = "#d75f00";
        underline = true;
      } "*.pptxm *.pptsm")
      (rule { fg = "#ffd787"; } "*.prisma")
      (rule { fg = "#5fd787"; } "*.csv *.tsv")
      (rule { fg = "#87d700"; } "*.numbers *.ods")
      (rule { fg = "#5fd700"; } "*.xla")
      (rule { fg = "#87d700"; } "*.xls *.xlsx")
      (rule {
        fg = "#87d700";
        underline = true;
      } "*.xlsxm")
      (rule {
        fg = "#5fafaf";
        underline = true;
      } "*.xltm")
      (rule { fg = "#5fafaf"; } "*.xltx")
      (rule { fg = "#d75f00"; } "*.key")
      (rule { bold = true; } ''
        *config *cfg *conf *rc *authorized_keys *known_hosts *.ini *.plist *.profile
        *.bash_profile *.bash_login *.bash_logout *.zshenv *.zprofile *.zlogin *.zlogout *.viminfo
        *.pcf *.psf *.hidden-color-scheme *.hidden-tmTheme *.last-run *.merged-ca-bundle
        *.sublime-build *.sublime-commands *.sublime-keymap *.sublime-settings *.sublime-snippet
        *.sublime-project *.sublime-workspace *.tmTheme *.user-ca-bundle *.rstheme *.epf
      '')
      (rule { fg = "#ff005f"; } "*.git *.github")
      (rule { fg = "#585858"; } "*.gitignore *.gitattributes *.gitmodules")
      (rule { fg = "#d78700"; } "*.awk *.bash *.bat *.BAT *.sed *.sh *.zsh *.fish *.vim *.kak")
      (rule { fg = "#00d75f"; } "*.ahk *.py *.ipynb *.xsh *.rb *.gemspec")
      (rule { fg = "#ff8700"; } "*.pl")
      (rule { fg = "#ff5f5f"; } "*.pm")
      (rule { fg = "#87d787"; } "*.t")
      (rule { fg = "#ffd787"; } "*.msql *.mysql *.prql *.pgsql *.sql")
      (rule {
        fg = "#5f8700";
        bold = true;
      } "*.tcl")
      (rule { fg = "#00ffaf"; } "*.r *.R")
      (rule { fg = "#5fd7ff"; } "*.gs")
      (rule { fg = "#00d75f"; } "*.clj *.cljs *.cljc *.cljw *.scala *.sc")
      (rule { fg = "#00ffff"; } "*.dart")
      (rule { fg = "#5fd7ff"; } "*.asm *.cl *.ml *.lisp *.rkt *.el")
      (rule { fg = "#626262"; } "*.elc *.eln")
      (rule { fg = "#5fd7ff"; } "*.lua *.moon *.c *.C")
      (rule { fg = "#87afd7"; } "*.h *.H *.tcc")
      (rule { fg = "#5fd7ff"; } "*.c++")
      (rule { fg = "#87afd7"; } "*.h++ *.hpp *.hxx *.ii *.M *.m")
      (rule { fg = "#5fd7ff"; } ''
        *.cc *.cs *.cp *.cpp *.cxx *.cr *.go *.f *.F *.for *.ftn *.f90 *.F90 *.f95 *.F95 *.f03
        *.F03 *.f08 *.F08 *.nim *.nimble
      '')
      (rule { fg = "#87afd7"; } "*.s *.S")
      (rule { fg = "#5fd7ff"; } "*.rs")
      (rule { fg = "#ffafff"; } "*.scpt *.swift")
      (rule { fg = "#5fd7ff"; } "*.sx *.vala *.vapi")
      (rule { fg = "#87afd7"; } "*.hi")
      (rule { fg = "#5fd7ff"; } "*.hs *.lhs *.agda *.lagda *.lagda.tex *.lagda.rst *.lagda.md")
      (rule { fg = "#87afd7"; } "*.agdai")
      (rule { fg = "#5fd7ff"; } "*.zig *.v")
      (rule { fg = "#585858"; } "*.pyc")
      (rule { fg = "#d75f87"; } "*.tf *.tfstate *.tfvars")
      (rule {
        fg = "#870087";
        bold = true;
      } "*.http *.eml")
      (rule {
        fg = "#8787ff";
        bold = true;
      } "*.css *.less *.sass *.scss")
      (rule {
        fg = "#af005f";
        bold = true;
      } "*.htm *.html *.jhtm *.mht")
      (rule {
        fg = "#af5fff";
        bold = true;
      } "*.mustache *.ejs *.pug *.svelte *.vue *.astro")
      (rule {
        fg = "#5fafd7";
        bold = true;
      } "*.js *.jsx *.ts *.tsx *.mjs *.cjs")
      (rule {
        fg = "#5fd7af";
        bold = true;
      } "*.coffee *.java *.jsm *.jsp")
      (rule { fg = "#5fd7ff"; } "*.php *.ctp *.twig *.vb *.vba *.vbs")
      (rule { fg = "#afff5f"; } "*Containerfile")
      (rule { fg = "#585858"; } "*.containerignore")
      (rule { fg = "#afff5f"; } "*Dockerfile")
      (rule { fg = "#585858"; } "*.dockerignore")
      (rule { fg = "#afff5f"; } "*Makefile")
      (rule { fg = "#767676"; } "*MANIFEST")
      (rule { fg = "#585858"; } "*pm_to_blib")
      (rule { fg = "#afff5f"; } "*.nix")
      (rule { fg = "#d7af00"; } "*.dhall")
      (rule { fg = "#afff5f"; } "*.rake")
      (rule { fg = "#6c6c6c"; } "*.am *.in *.hin *.scan *.m4 *.old *.out")
      (rule { fg = "#808080"; } "*.SKIP")
      (rule {
        fg = "#080808";
        bg = "#ff005f";
      } "*.diff")
      (rule {
        fg = "#080808";
        bg = "#ff005f";
        bold = true;
      } "*.patch")
      (rule { fg = "#875faf"; } ''
        *.bmp *.dicom *.tiff *.tif *.TIFF *.cdr *.flif *.gif *.icns *.ico *.jpeg *.JPG *.jpg *.jxl
        *.nth *.png *.psd *.pxd *.pxm *.xpm *.webp
      '')
      (rule { fg = "#875fff"; } "*.ai *.eps *.epsf *.drw *.ps *.svg")
      (rule { fg = "#87d787"; } ''
        *.avi *.divx *.IFO *.m2v *.m4v *.mkv *.MOV *.mov *.mp4 *.mpeg *.mpg *.ogm *.rmvb *.sample
        *.wmv
      '')
      (rule { fg = "#87d7af"; } "*.3g2 *.3gp *.gp3 *.webm *.gp4 *.asf *.flv *.ogv *.f4v")
      (rule {
        fg = "#87d7af";
        bold = true;
      } "*.VOB *.vob")
      (rule { fg = "#87d7ff"; } "*.ass *.srt *.ssa *.sub *.sup *.vtt")
      (rule
        {
          fg = "#af875f";
          bold = true;
        }
        ''
          *.3ga *.S3M *.aac *.amr *.au *.caf *.dat *.dts *.fcm *.m4a *.mod *.mp3 *.mp4a *.oga *.ogg
          *.opus *.s3m *.sid *.wma
        ''
      )
      (rule {
        fg = "#af8700";
        bold = true;
      } "*.ape *.aiff *.cda *.flac *.alac *.mid *.midi *.pcm *.wav *.wv *.wvc")
      (rule { fg = "#5f8787"; } "*.afm *.fon *.fnt *.pfb *.pfm *.ttf *.otf *.woff *.woff2 *.PFA *.pfa")
      (rule { fg = "#00d700"; } ''
        *.7z *.a *.arj *.br *.bz2 *.cpio *.gz *.lrz *.lz *.lzma *.lzo *.rar *.s7z *.sz *.tar *.tbz
        *.tgz *.warc *.WARC *.xz *.z *.zip *.zipx *.zoo *.zpaq *.zst *.zstd *.zz
      '')
      (rule { fg = "#ffaf5f"; } ''
        *.apk *.ipa *.deb *.rpm *.jad *.jar *.ear *.war *.cab *.pak *.pk3 *.vdf *.vpk *.bsp *.dmg
        *.crx *.xpi
      '')
      (rule { fg = "#af0000"; } ''
        *.iso *.img *.bin *.nrg *.qcow *.fvd *.sparseimage *.toast *.vcd *.vdi *.vhd *.vhdx *.vfd
        *.vmdk
      '')
      (rule { fg = "#808080"; } "*.swp *.swo *.tmp *.sassc")
      (rule { fg = "#0087ff"; } "*.pacnew")
      (rule { fg = "#626262"; } ''
        *.un~ *.orig *.BUP *.bak *.o *core *.mdump *.rlib *.dll *.aria2 *.dump *.stackdump
        *.zcompdump *.zwc
      '')
      (rule {
        fg = "#4e4e4e";
      } "*.part *.r[0-9] *.r[0-9][0-9] *.zx[0-9] *.zx[0-9][0-9] *.z[0-9] *.z[0-9][0-9]")
      (rule { fg = "#a8a8a8"; } "*.pid *.state *lockfile *lock")
      (rule {
        fg = "#d70000";
        bold = true;
      } "*.err *.error *.stderr")
      (rule { fg = "#00875f"; } "*.pcap *.cap *.dmp")
      (rule { fg = "#87d700"; } "*.allow")
      (rule { fg = "#ff0000"; } "*.deny")
      (rule { fg = "#00d7ff"; } ''
        *.service *@.service *.socket *.swap *.device *.mount *.automount *.target *.path *.timer
        *.snapshot
      '')
      (rule { fg = "#00afff"; } "*.lnk")
      (rule { fg = "#87d7d7"; } ''
        *.application *.cue *.description *.directory *.m3u *.m3u8 *.md5 *.properties *.sfv
        *.theme *.torrent *.urlview *.webloc
      '')
      (rule { fg = "#d7ff87"; } ''
        *.asc *.bfe *.enc *.gpg *.signature *.sig *.p12 *.pem *.pgp *.p7s *id_dsa *id_rsa
        *id_ecdsa *id_ed25519
      '')
      (rule { fg = "#ff87ff"; } ''
        *.32x *.cdi *.fm2 *.rom *.sav *.st *.a00 *.a52 *.A64 *.a64 *.a78 *.adf *.atr *.gb *.gba
        *.gbc *.gel *.gg *.ggl *.ipk *.j64 *.nds *.nes *.sms
      '')
      (rule { fg = "#87ffaf"; } "*.8xp *.8eu *.82p *.83p *.8xe")
      (rule { fg = "#ffaf87"; } "*.stl *.dwg *.ply *.wrl")
      (rule { fg = "#af8700"; } "*.vert *.comp *.frag")
      (rule { fg = "#ffafaf"; } "*.spv")
      (rule { fg = "#875faf"; } "*.wgsl")
      (rule { fg = "#ff8700"; } "*.xib")
      (rule { fg = "#d75f00"; } "*.iml")
      (rule { fg = "#4e4e4e"; } "*.DS_Store *.localized *.CFUserTextEncoding *CodeResources *PkgInfo")
      (rule { fg = "#5f00ff"; } "*.nib *.car")
      (rule { fg = "#626262"; } "*.dylib")
      (rule { bold = true; } "*.entitlements *.pbxproj *.strings")
      (rule { fg = "#ff0000"; } "*.storyboard")
      (rule { bold = true; } "*.xcconfig *.xcsettings *.xcuserstate *.xcworkspacedata")
      (rule { fg = "#ffffff"; } ''
        *.pot *.pcb *.mm *.gbr *.scm *.xcf *.spl *.Rproj *.sis *.1p *.3p *.cnc *.def *.ex
        *.example *.feature *.ger *.ics *.map *.mf *.mfasl *.mi *.mtx *.pc *.pi *.plt *.rdf *.ru
        *.sch *.sty *.sug *.tdy *.tfm *.tfnt *.tg *.vcard *.vcf *.xln
      '')
    ];
  };

  programs.vim = {
    enable = true;
    plugins = with pkgs.vimPlugins; [
      vim-airline
      fzf-vim
    ];
    extraConfig = ''
      filetype plugin indent on
      syntax on
      set autoindent expandtab smarttab tabstop=4 shiftwidth=4
      set hlsearch incsearch showcmd ruler number laststatus=2
    '';
  };

  xdg.configFile."ghostty/config" = lib.mkIf isDarwin {
    text = ''
      config-file = ?~/.config/ghostty/theme

      font-family = VictorMono Nerd Font Mono
      font-family-bold = VictorMono Nerd Font Mono
      font-family-italic = VictorMono Nerd Font Mono
      font-family-bold-italic = VictorMono Nerd Font Mono
      font-style = SemiBold
      font-style-bold = Bold
      font-style-italic = Bold
      font-style-bold-italic = Bold
      font-size = 14

      window-padding-x = 10
      window-padding-y = 10
      split-divider-color = #484848
      unfocused-split-opacity = 0.8
      cursor-style = block
      macos-option-as-alt = true
      quit-after-last-window-closed = true

      keybind = super+1=goto_tab:1
      keybind = super+2=goto_tab:2
      keybind = super+3=goto_tab:3
      keybind = super+4=goto_tab:4
      keybind = super+5=goto_tab:5
      keybind = super+6=goto_tab:6
      keybind = super+7=goto_tab:7
      keybind = super+8=goto_tab:8
      keybind = super+9=goto_tab:9
      keybind = super+period=text:\x1b.
      keybind = shift+enter=text:\x1b[13;2u

      config-file = ?~/.config/ghostty/local
    '';
  };

  xdg.configFile."herdr/config.toml" = lib.mkIf isDarwin {
    source = (pkgs.formats.toml { }).generate "herdr-config.toml" {
      onboarding = false;
      keys = {
        prefix = "ctrl+b";
        new_workspace = "prefix+n";
        workspace_picker = "prefix+w";
        previous_workspace = "prefix+shift+left";
        next_workspace = "prefix+shift+right";
        switch_workspace = "prefix+shift+1..9";
        new_tab = "prefix+t";
        previous_tab = "prefix+left";
        next_tab = "prefix+right";
        switch_tab = "prefix+1..9";
        split_vertical = "";
        split_horizontal = "";
      };
      theme.name = "terminal";
      ui = {
        prompt_new_tab_name = false;
        agent_panel_sort = "priority";
        toast = {
          delivery = "herdr";
          delay_seconds = 5;
        };
        sound.enabled = false;
      };
    };
  };
}
