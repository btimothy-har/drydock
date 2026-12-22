# Exact provider version; it, with its release date, is also in pins.json (recipe/check-pins.sh
# fails when the pin is not pinned to that version here, or is younger than 5 days).
terraform {
  required_version = ">= 1.8"

  required_providers {
    vultr = {
      source  = "vultr/vultr"
      version = "2.34.0"
    }
  }
}
