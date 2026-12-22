variable "label" {
  description = "Name of the volume: its label at Vultr."
  type        = string

  validation {
    condition     = can(regex("^[a-z0-9-]{1,32}$", var.label))
    error_message = "The volume name must be lowercase letters, digits and dashes, at most 32 characters."
  }
}

variable "region" {
  description = "Vultr region ID of the volume. It cannot change: a volume only attaches to a server of its region."
  type        = string
}

variable "size_gb" {
  description = "Size of the volume in GB. It can grow in place and never shrink."
  type        = number
}

variable "kind" {
  description = "The kind of the volume, fixed when it is made."
  type        = string

  validation {
    condition     = contains(["performance", "standard"], var.kind)
    error_message = "The kind of a volume is performance or standard."
  }
}

variable "attached_to" {
  description = "Vultr instance ID of the server the volume is attached to. Null states no opinion: it never detaches a volume."
  type        = string
  default     = null
}
