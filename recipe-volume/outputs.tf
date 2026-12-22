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

output "attached_to" {
  description = "Vultr instance ID of the server the volume is attached to; empty when it is free."
  value       = vultr_block_storage.volume.attached_to_instance
}
