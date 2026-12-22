output "id" {
  description = "Vultr volume ID."
  value       = vultr_block_storage.volume.id
}

output "mount_id" {
  description = "The serial the server sees the disk under."
  value       = vultr_block_storage.volume.mount_id
}

output "size_gb" {
  description = "Size of the volume in GB."
  value       = vultr_block_storage.volume.size_gb
}

output "region" {
  description = "Vultr region ID of the volume."
  value       = vultr_block_storage.volume.region
}

output "kind" {
  description = "The kind of the volume, performance or standard; null for a block type drydock has no word for."
  value       = one([for kind, type in local.block_types : kind if type == vultr_block_storage.volume.block_type])
}

output "attached_to" {
  description = "Vultr instance ID of the server the volume is attached to; empty when it is free."
  value       = vultr_block_storage.volume.attached_to_instance
}
