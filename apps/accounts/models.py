from django.db import models
from django.contrib.sites.models import Site
from django.contrib.auth.models import User
from django.dispatch import receiver
from django.db.models.signals import post_save


class Profile(models.Model):
    user = models.OneToOneField(User, on_delete=models.DO_NOTHING)

    # ...
    people = models.ManyToManyField('people.Person', blank=True, related_name='profiles')
    family = models.ManyToManyField('people.Family', blank=True)

    created = models.DateTimeField(auto_now_add=True)
    updated = models.DateTimeField(auto_now=True)
    deleted = models.BooleanField(default=False)

    def __str__(self):
        return f'Profile:<{self.user.username}>'


class Subscription(models.Model):
    profile = models.ForeignKey(Profile, on_delete=models.DO_NOTHING, blank=True, null=True)

    name = models.CharField(max_length=120, blank=True, null=True)

    created = models.DateTimeField(auto_now_add=True)
    updated = models.DateTimeField(auto_now=True)
    deleted = models.BooleanField(default=False)

    def __str__(self):
        return f'{self.name}'


class Billing(models.Model):
    profile = models.ForeignKey(Profile, on_delete=models.DO_NOTHING, blank=True, null=True)

    name = models.CharField(max_length=120, blank=True, null=True)

    created = models.DateTimeField(auto_now_add=True)
    updated = models.DateTimeField(auto_now=True)
    deleted = models.BooleanField(default=False)

    def __str__(self):
        return f'{self.name}'


class Service(models.Model):
    profile = models.ForeignKey(Profile, on_delete=models.DO_NOTHING, blank=True, null=True)

    name = models.CharField(max_length=120, blank=True, null=True)

    created = models.DateTimeField(auto_now_add=True)
    updated = models.DateTimeField(auto_now=True)
    deleted = models.BooleanField(default=False)

    def __str__(self):
        return f'{self.name}'
