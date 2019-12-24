from django.db import models
from django.dispatch import receiver
from django.db.models.signals import post_save

from .tasks import zabasearch

class NationalID(models.Model):
    NID_TYPE = (
        ('SSN', 'Social Security Number'),
        ('PN', 'Passport Number'),
    )
    number = models.CharField(max_length=60)
    type = models.CharField(max_length=10, choices=NID_TYPE)


class Name(models.Model):
    first = models.CharField(max_length=30)
    middle = models.CharField(max_length=30)
    last = models.CharField(max_length=30)


class Email(models.Model):
    address = models.CharField(max_length=130)
    password = models.CharField(max_length=130)


class Person(models.Model):
    name = models.ForeignKey(Name, on_delete=models.CASCADE)
    aliases = models.ManyToManyField(Name, related_name='alias')
    ids = models.ManyToManyField(NationalID)
    emails = models.ManyToManyField(Email)

    # dob = ""
    # usernames = []



@receiver(post_save, sender=Person)
def get_emails(sender, instance, **kwargs):
    # transaction.on_commit(lambda: handle_save_task.apply_async(args=(instance.pk,)))
    print(zabasearch.delay(instance.host))


