# Exact provider versions; each one, with its release date, is also in pins.json
# (check-pins.sh fails when a pin in pins.json is not pinned to that version here, or is younger than 5 days).
terraform {
  required_version = ">= 1.8"

  required_providers {
    vultr = {
      source  = "vultr/vultr"
      version = "2.34.0"
    }
    cloudflare = {
      source  = "cloudflare/cloudflare"
      version = "5.30.0"
    }
    tailscale = {
      source  = "tailscale/tailscale"
      version = "0.30.0"
    }
  }

  # The state is committed, so it is encrypted. The passphrase comes from the
  # environment (TF_VAR_state_passphrase), never from a file.
  encryption {
    key_provider "pbkdf2" "state" {
      passphrase = var.state_passphrase
    }
    method "aes_gcm" "state" {
      keys = key_provider.pbkdf2.state
    }
    state {
      method   = method.aes_gcm.state
      enforced = true
    }
    plan {
      method   = method.aes_gcm.state
      enforced = true
    }
  }
}
