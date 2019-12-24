from django.db import models
from django.db import transaction
from django.dispatch import receiver
from django.db.models.signals import post_save

from .tasks import add, wget


class SMTPService(models.Model):
    pass

class EmailService(models.Model):
    host = models.CharField(max_length=130)
    address = models.CharField(max_length=130)
    password = models.CharField(max_length=130)


class EmailRecord(models.Model):
    # from
    # to
    # subject
    # body
    # time
    pass


@receiver(post_save, sender=EmailService)
def get_emails(sender, instance, **kwargs):
    # transaction.on_commit(lambda: handle_save_task.apply_async(args=(instance.pk,)))
    val = add.delay(3, 3)
    print(wget.delay(instance.host))
    print(instance, val)

