variable "apps" {
  description = "The server's apps, by name. drydock renders it into TF_VAR_apps; it is not set by hand."
  type = map(object({
    port    = number
    private = optional(string)
    public  = optional(string)
    zone    = optional(string)
  }))
  default = {}

  validation {
    condition     = alltrue([for a in values(var.apps) : a.private == null || can(regex("^[a-z][a-z0-9-]{0,30}$", a.private))])
    error_message = "A private name must be lowercase letters, digits and dashes, starting with a letter, at most 31 characters."
  }

  validation {
    condition     = length(compact([for a in values(var.apps) : a.private])) == length(distinct(compact([for a in values(var.apps) : a.private])))
    error_message = "Two apps share a private name."
  }

  validation {
    condition     = length(compact([for a in values(var.apps) : a.public])) == length(distinct(compact([for a in values(var.apps) : a.public])))
    error_message = "Two apps share a public host."
  }

  validation {
    condition     = alltrue([for a in values(var.apps) : a.public == null || a.zone != null])
    error_message = "An app with a public host needs the Cloudflare zone of that host (zone)."
  }

  validation {
    condition     = alltrue([for a in values(var.apps) : (a.public == null || a.zone == null) ? true : (a.public == a.zone || endswith(a.public, ".${a.zone}"))])
    error_message = "A public host must be its zone or end with a dot and its zone."
  }
}
