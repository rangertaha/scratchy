from django.db import models
from django.dispatch import receiver
from django.db.models.signals import post_save

from .tasks import zabasearch


class Person(models.Model):
    first_name = models.CharField(max_length=30, blank=True, null=True)
    middle_name = models.CharField(max_length=30, blank=True, null=True)
    last_name = models.CharField(max_length=30, blank=True, null=True)
    dob = models.DateField(blank=True, null=True)

    # Relations
    aliases = models.ManyToManyField(
        'self', related_name='aliases', blank=True)
    family = models.ManyToManyField('self', through='FamilyMembers')

    created = models.DateTimeField(auto_now_add=True)
    updated = models.DateTimeField(auto_now=True)
    enabled = models.BooleanField(default=True)
    active = models.BooleanField(default=True)

    def full_name(self):
        return f'{self.first_name} {self.middle_name} {self.last_name}'


class FamilyMembers(models.Model):
    person = models.ForeignKey(Person, on_delete=models.CASCADE)
    member = models.ForeignKey(
        Person, on_delete=models.CASCADE, related_name='relatives')
    label = models.CharField(max_length=30)


class Profile(models.Model):
    person = models.ForeignKey(
        Person, blank=True, null=True, on_delete=models.DO_NOTHING)
    site = models.ForeignKey(
        'website.Domain', blank=True, null=True, on_delete=models.DO_NOTHING)

    username = models.CharField(max_length=130)
    email = models.CharField(max_length=130)
    url = models.URLField(blank=True)

    created = models.DateTimeField(auto_now_add=True)
    updated = models.DateTimeField(auto_now=True)
    enabled = models.BooleanField(default=True)
    active = models.BooleanField(default=True)


class Email(models.Model):
    person = models.ForeignKey(Person, blank=True, null=True,
        on_delete=models.DO_NOTHING)
    site = models.ForeignKey('website.Domain', blank=True, null=True,
        on_delete=models.DO_NOTHING)

    address = models.CharField(max_length=130)
    password = models.CharField(max_length=130)

    created = models.DateTimeField(auto_now_add=True)
    updated = models.DateTimeField(auto_now=True)
    enabled = models.BooleanField(default=True)
    active = models.BooleanField(default=True)


class NationalID(models.Model):
    person = models.ForeignKey(Person, blank=True, null=True,
        on_delete=models.DO_NOTHING)

    NID_TYPE = (
        ('SSN', 'Social Security Number'),
        ('PN', 'Passport Number'),
    )
    number = models.CharField(max_length=60)
    type = models.CharField(max_length=10, choices=NID_TYPE)
    enabled = models.BooleanField(default=True)
    active = models.BooleanField(default=True)


class Address(models.Model):
    person = models.ForeignKey(Person, blank=True, null=True,
        on_delete=models.DO_NOTHING)

    name = models.CharField(max_length=130, blank=True)
    address = models.CharField(max_length=130, blank=True)
    city = models.CharField(max_length=130, blank=True)
    state = models.CharField(max_length=130, blank=True)
    zipcode = models.CharField(max_length=130, blank=True)
    active = models.BooleanField(default=True)


class Phone(models.Model):
    person = models.ForeignKey(Person, blank=True, null=True,
        on_delete=models.DO_NOTHING)

    number = models.CharField(max_length=130)

    enabled = models.BooleanField(default=True)
    active = models.BooleanField(default=True)


#
# @receiver(post_save, sender=Person)
# def get_emails(sender, instance, **kwargs):
#     # transaction.on_commit(lambda: handle_save_task.apply_async(args=(instance.pk,)))
#     print(zabasearch.delay(instance.host))


