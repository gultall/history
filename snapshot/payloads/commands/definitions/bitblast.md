Boot the Gultall release installer and choose **Installer** from the graphical menu.
Select **Continue** on the welcome screen.
Select disks for the system and `/data`. Change the suggested partition sizes
or choose **Custom partitioning** to select partitions, add or delete them
and assign mount roles. Size fields accept entries such as `64 GB`, `500 MB`
and `1.5 GiB`. MB and GB use powers of 1000. MiB and GiB use powers of 1024.
Sizes round up to a 512-byte sector. Use the unit buttons for a size without
a suffix.

**Use free space** preserves a verified GPT. When the disk has no verified
GPT, select **Replace partitions** to initialize it. This replaces the
entire partition map and removes access to any existing partitions,
including those outside the new partition ranges.

On a fresh installation, add one or more local accounts after selecting the
storage layout. The first account owns the machine. Enter each password
twice, then choose **Add Account** below the fields. Use either eye button
to show or hide that draft password field. To remove a pending enrollment,
select it and choose **Delete Account** beside the list. The first remaining
account becomes the owner if the previous owner is removed. Automatic login
starts off. Use the automatic-login control to select an enrolled account
or turn it off. Deleting the account selected for automatic login turns
that option off.

Review the disk identities, partition ranges and mount roles. Check the
acknowledgement to enable **Install Gultall**. Select **Cancel** to clear
the acknowledgement or **Back** to change the layout. During installation,
**Stop at safe point** requests a stop at the next verified stage boundary. After
verified installation, detach the installer and boot the target. The Bitblast
program is packaged only on the live installer image.

Choose **Find existing Gultall** to replace the system and Gultall's dedicated
EFI partition while retaining `/data`. Bitblast requires a supported account
database with matching private homes on the retained partition. Earlier
installations without that database are ineligible. If the filesystem needs
recovery or account validation fails, Bitblast returns to the storage screen
with the reason before writing to the targets.
