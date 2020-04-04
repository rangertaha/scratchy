from django.db import models
from django.contrib.auth.models import User


class Person(models.Model):
    # Details
    first_name = models.CharField(max_length=30, blank=True, null=True)
    middle_name = models.CharField(max_length=30, blank=True, null=True)
    last_name = models.CharField(max_length=30, blank=True, null=True)
    dob = models.DateField(blank=True, null=True)
    dod = models.DateField(blank=True, null=True)

    # Relations
    relatives = models.ManyToManyField('self', blank=True)

    # Metadata
    created = models.DateTimeField(auto_now_add=True)
    updated = models.DateTimeField(auto_now=True)
    deleted = models.BooleanField(default=False)

    @property
    def full_name(self):
        return f'{self.first_name} {self.middle_name} {self.last_name}'

    def __str__(self):
        return self.full_name

    class Meta:
        verbose_name_plural = "People"



class NationalID(models.Model):
    person = models.ForeignKey(Person, blank=True, null=True,
        on_delete=models.DO_NOTHING)

    ID_TYPE = (
        ('SSN', 'Social Security Number'),
        ('PN', 'Passport Number'),
    )
    value = models.CharField(max_length=60)
    type = models.CharField(max_length=10, choices=ID_TYPE)

    created = models.DateTimeField(auto_now_add=True)
    updated = models.DateTimeField(auto_now=True)
    deleted = models.BooleanField(default=False)

    @property
    def partial(self):
        vlen = len(self.value)
        return self.value[:int(vlen/2)] + '*'*int(vlen/2)

    def nid(self):
        return f'{self.type}:{self.value}'

    def __str__(self):
        return self.partial


class Address(models.Model):
    person = models.ForeignKey(Person, blank=True, null=True,
        on_delete=models.DO_NOTHING)

    name = models.CharField(max_length=130, blank=True)
    address = models.CharField(max_length=130, blank=True)
    city = models.CharField(max_length=130, blank=True)
    state = models.CharField(max_length=130, blank=True)
    zipcode = models.CharField(max_length=130, blank=True)

    created = models.DateTimeField(auto_now_add=True)
    updated = models.DateTimeField(auto_now=True)
    valid = models.BooleanField(default=True)
    deleted = models.BooleanField(default=False)

    def __str__(self):
        return f'{self.address} {self.city} {self.state} {self.zipcode}'

    class Meta:
        verbose_name_plural = "Addresses"


class Phone(models.Model):
    person = models.ForeignKey(Person, blank=True, null=True,
        on_delete=models.DO_NOTHING)
    PHONE_TYPE = (
        ('HOME', 'Home Phone'),
        ('CELL', 'Cell Phone'),
    )
    type = models.CharField(max_length=10, choices=PHONE_TYPE)
    number = models.CharField(max_length=130)

    created = models.DateTimeField(auto_now_add=True)
    updated = models.DateTimeField(auto_now=True)
    valid = models.BooleanField(default=True)
    deleted = models.BooleanField(default=False)

    def __str__(self):
        return f'{self.number}'




# @receiver(post_save, sender=Person)
# def get_emails(sender, instance, **kwargs):
#     stampy.event.send('get_email', sender.serialize())
#     # transaction.on_commit(lambda: handle_save_task.apply_async(args=(instance.pk,)))
#     result = zabasearch.delay(instance.host)
#     stampy.event.send(result)


