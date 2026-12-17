variable "state_passphrase" {
  description = "Passphrase of the state encryption; set TF_VAR_state_passphrase from the environment."
  type        = string
  sensitive   = true

  validation {
    condition     = length(var.state_passphrase) >= 16
    error_message = "The state passphrase must be at least 16 characters."
  }
}

variable "server_name" {
  description = "Name of the server: instance label and hostname, and Tailscale host name."
  type        = string

  validation {
    condition     = can(regex("^[a-z][a-z0-9-]{0,30}$", var.server_name))
    error_message = "The server name must be lowercase letters, digits and dashes, starting with a letter, at most 31 characters (the record's rule)."
  }
}

variable "region" {
  description = "Vultr region ID of the server."
  type        = string
}

variable "plan" {
  description = "Vultr plan ID of the server."
  type        = string
}

variable "os_name" {
  description = "Exact Vultr OS name of the image, as the OS list shows it."
  type        = string
}

variable "network_description" {
  description = "Description of the existing Vultr network the server joins. The network is looked up, never managed."
  type        = string
}

variable "admin_ssh_public_key" {
  description = "Public SSH key of the admin user on the server; set TF_VAR_admin_ssh_public_key from the environment (op.env reads it from 1Password)."
  type        = string

  validation {
    condition     = can(regex("^ssh-ed25519 [^\\r\\n]+$", var.admin_ssh_public_key))
    error_message = "The admin key must be one ssh-ed25519 public key line; a private key is refused."
  }
}

variable "tailscale_tag" {
  description = "Tailscale tag the server joins with, for example tag:name."
  type        = string

  validation {
    condition     = startswith(var.tailscale_tag, "tag:")
    error_message = "The Tailscale tag must start with \"tag:\"."
  }
}

variable "backups_schedule" {
  description = "Vultr backup schedule; null (the default) leaves backups off."
  type = object({
    type = string
    hour = optional(number)
    dow  = optional(number)
    dom  = optional(number)
  })
  default = null
}
